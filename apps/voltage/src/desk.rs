//! A drawing while it is worked on: what is picked, moving, turning, wiring, and the way back. No window code.

use std::collections::BTreeSet;

use quarter_schematic::{GRID, Item, Placed, Point, Sheet, Turn, symbol};

/// How many steps back are kept.
const STEPS: usize = 300;

#[derive(Debug, Clone, Default)]
pub struct Desk {
    pub sheet: Sheet,
    pub picked: BTreeSet<usize>,
    back: Vec<Sheet>,
    ahead: Vec<Sheet>,
    /// What redo held before the last step, given back when that step comes to nothing (audit M5).
    held: Vec<Sheet>,
    saved: Sheet,
    /// Grows with every change, so a window knows when to look again.
    pub version: u64,
}

pub fn snap(x: f32, y: f32) -> Point {
    let one = |v: f32| (v / GRID as f32).round() as i32 * GRID;
    (one(x), one(y))
}

fn near_line((x, y): (f32, f32), a: Point, b: Point) -> f32 {
    let (ax, ay, bx, by) = (a.0 as f32, a.1 as f32, b.0 as f32, b.1 as f32);
    let (dx, dy) = (bx - ax, by - ay);
    let len = dx * dx + dy * dy;
    let t = if len > 0. { (((x - ax) * dx + (y - ay) * dy) / len).clamp(0., 1.) } else { 0. };
    (x - ax - t * dx).hypot(y - ay - t * dy)
}

impl Desk {
    pub fn open(sheet: Sheet) -> Desk {
        Desk { saved: sheet.clone(), sheet, ..Desk::default() }
    }

    /// The drawing as it was opened or saved last.
    pub fn saved(&self) -> &Sheet {
        &self.saved
    }

    pub fn is_dirty(&self) -> bool {
        self.sheet != self.saved
    }

    pub fn mark_saved(&mut self) {
        self.saved = self.sheet.clone();
    }

    /// Call it before a change. The change is then one step back.
    pub fn step(&mut self) {
        self.back.push(self.sheet.clone());
        if self.back.len() > STEPS {
            self.back.remove(0);
        }
        self.held = std::mem::take(&mut self.ahead);
        self.version += 1;
    }

    /// Forgets the last step when nothing came of it.
    pub fn drop_empty_step(&mut self) {
        if self.back.last() == Some(&self.sheet) {
            self.back.pop();
            // A press that moved nothing leaves redo as it was.
            self.ahead = std::mem::take(&mut self.held);
        }
    }

    pub fn undo(&mut self) -> bool {
        let Some(s) = self.back.pop() else { return false };
        self.ahead.push(std::mem::replace(&mut self.sheet, s));
        self.picked.clear();
        self.version += 1;
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(s) = self.ahead.pop() else { return false };
        self.back.push(std::mem::replace(&mut self.sheet, s));
        self.picked.clear();
        self.version += 1;
        true
    }

    /// What is at a place of the sheet. `reach` is how near is near enough.
    pub fn at(&self, p: (f32, f32), reach: f32) -> Option<usize> {
        let inside = |(l, t, r, b): (i32, i32, i32, i32)| p.0 >= l as f32 - reach && p.0 <= r as f32 + reach && p.1 >= t as f32 - reach && p.1 <= b as f32 + reach;
        let find = |f: &dyn Fn(&Item) -> bool| self.sheet.items.iter().rposition(f);
        // A name or a wire is small, so it comes before the part it touches; the part wins where both are near its middle.
        find(&|i| matches!(i, Item::Flag(q, _) if (p.0 - q.0 as f32).hypot(p.1 - q.1 as f32) < 14. + reach * 0.5 && p.1 > q.1 as f32 - 4.))
            .or_else(|| find(&|i| matches!(i, Item::Part(x) if { let (l, t, r, b) = x.bounds(); inside((l + 4, t + 10, r - 4, b - 10)) })))
            .or_else(|| find(&|i| matches!(i, Item::Wire(a, b) if near_line(p, *a, *b) <= reach)))
            .or_else(|| find(&|i| matches!(i, Item::Part(x) if inside(x.bounds()))))
            .or_else(|| find(&|i| matches!(i, Item::Text { at, text, .. } if p.0 >= at.0 as f32 - reach && p.0 <= at.0 as f32 + 8.5 * text.lines().map(|l| l.chars().count()).max().unwrap_or(0) as f32 && p.1 >= at.1 as f32 - 12. && p.1 <= at.1 as f32 - 12. + 20. * text.lines().count().max(1) as f32)))
    }

    /// Everything that is wholly inside a box.
    pub fn inside(&self, a: (f32, f32), b: (f32, f32)) -> BTreeSet<usize> {
        let (l, t, r, d) = (a.0.min(b.0), a.1.min(b.1), a.0.max(b.0), a.1.max(b.1));
        let has = |p: Point| p.0 as f32 >= l && p.0 as f32 <= r && p.1 as f32 >= t && p.1 as f32 <= d;
        self.sheet
            .items
            .iter()
            .enumerate()
            .filter(|(_, i)| match i {
                Item::Wire(a, b) => has(*a) && has(*b),
                Item::Flag(p, _) | Item::Text { at: p, .. } => has(*p),
                Item::Part(p) => {
                    let (l, t, r, b) = p.bounds();
                    has((l, t)) && has((r, b))
                }
                Item::Other(_) => false,
            })
            .map(|(i, _)| i)
            .collect()
    }

    /// Moves what is picked. Wires that end at it are drawn along, so nothing comes loose.
    pub fn move_by(&mut self, (dx, dy): Point) {
        if (dx, dy) == (0, 0) {
            return;
        }
        let shift = |p: &mut Point| (p.0, p.1) = (p.0 + dx, p.1 + dy);
        let mut ends: BTreeSet<Point> = BTreeSet::new();
        for i in &self.picked {
            match &self.sheet.items[*i] {
                Item::Part(p) => ends.extend(p.pins()),
                Item::Wire(a, b) => ends.extend([*a, *b]),
                Item::Flag(p, _) => _ = ends.insert(*p),
                _ => {}
            }
        }
        for (i, item) in self.sheet.items.iter_mut().enumerate() {
            match item {
                _ if self.picked.contains(&i) => match item {
                    Item::Wire(a, b) => {
                        shift(a);
                        shift(b);
                    }
                    Item::Flag(p, _) | Item::Text { at: p, .. } => shift(p),
                    Item::Part(p) => shift(&mut p.at),
                    Item::Other(_) => {}
                },
                Item::Wire(a, b) => {
                    for p in [a, b] {
                        if ends.contains(p) {
                            shift(p);
                        }
                    }
                }
                Item::Flag(p, _) if ends.contains(p) => shift(p),
                _ => {}
            }
        }
        self.version += 1;
    }

    /// While a drag goes on: what is picked stands `by` from where the drag began, at the last [`Desk::step`]. It is moved
    /// from there each time, or it would take along the wires of what it passes over and leave them pulled.
    pub fn drag_to(&mut self, by: Point) {
        let Some(from) = self.back.last() else { return };
        self.sheet = from.clone();
        self.version += 1;
        self.move_by(by);
    }

    /// Wires that stand askew after a move get a corner; those without a length go.
    pub fn straighten(&mut self) {
        let mut out: Vec<Item> = vec![];
        let picked: BTreeSet<Point> = self.picked.iter().filter_map(|i| if let Item::Part(p) = &self.sheet.items[*i] { Some(p.at) } else { None }).collect();
        for i in std::mem::take(&mut self.sheet.items) {
            match i {
                Item::Wire(a, b) if a == b => {}
                Item::Wire(a, b) if a.0 != b.0 && a.1 != b.1 => {
                    let corner = (b.0, a.1);
                    out.extend([Item::Wire(a, corner), Item::Wire(corner, b)]);
                }
                i => out.push(i),
            }
        }
        self.sheet.items = out;
        self.picked = self.sheet.parts().filter(|(_, p)| picked.contains(&p.at)).map(|(i, _)| i).collect();
    }

    /// A netlist has no parts to pick, to place or to join: its text is changed.
    pub fn is_deck(&self) -> bool {
        self.sheet.deck_text().is_some()
    }

    pub fn turn(&mut self, how: fn(Turn) -> Turn) {
        if self.is_deck() {
            return;
        }
        self.step();
        for i in self.picked.clone() {
            if let Item::Part(p) = &mut self.sheet.items[i] {
                // Around its middle, which stays on the grid.
                let (l, t, r, b) = p.bounds();
                p.turn = how(p.turn);
                let (l2, t2, r2, b2) = p.bounds();
                let off = snap(((l + r - l2 - r2) / 2) as f32, ((t + b - t2 - b2) / 2) as f32);
                p.at = (p.at.0 + off.0, p.at.1 + off.1);
            }
        }
        self.version += 1;
    }

    pub fn delete(&mut self) -> usize {
        if self.is_deck() {
            return 0;
        }
        let n = self.picked.len();
        if n > 0 {
            self.step();
            let gone = std::mem::take(&mut self.picked);
            let mut i = 0;
            self.sheet.items.retain(|_| {
                i += 1;
                !gone.contains(&(i - 1))
            });
        }
        n
    }

    /// Puts a part down with the next free name, and picks it.
    pub fn place(&mut self, name: &str, at: Point, turn: Turn) -> Option<usize> {
        let s = symbol(name).filter(|_| !self.is_deck())?;
        self.step();
        let free = self.sheet.free_name(s.prefix);
        self.sheet.items.push(Item::Part(Placed::new(s.name, at, turn, &free, s.value)));
        let i = self.sheet.items.len() - 1;
        self.picked = [i].into();
        Some(i)
    }

    pub fn name_wire(&mut self, at: Point, name: &str) {
        if self.is_deck() {
            return;
        }
        self.step();
        self.sheet.items.push(Item::Flag(at, name.into()));
        self.picked = [self.sheet.items.len() - 1].into();
    }

    /// One wire in two straight pieces: across first, then down.
    pub fn wire(&mut self, a: Point, b: Point) {
        if a == b || self.is_deck() {
            return;
        }
        self.step();
        let corner = (b.0, a.1);
        for (p, q) in [(a, corner), (corner, b)] {
            if p != q {
                self.sheet.items.push(Item::Wire(p, q));
            }
        }
        self.picked.clear();
    }

    /// Where a wire would end: at a pin or a wire's end that is near, or else on the grid.
    pub fn magnet(&self, p: (f32, f32), reach: f32) -> Point {
        let ends = self.sheet.items.iter().flat_map(|i| match i {
            Item::Part(x) => x.pins(),
            Item::Wire(a, b) => vec![*a, *b],
            Item::Flag(q, _) => vec![*q],
            _ => vec![],
        });
        let far = |q: &Point| (p.0 - q.0 as f32).hypot(p.1 - q.1 as f32);
        ends.filter(|q| far(q) <= reach).min_by(|a, b| far(a).total_cmp(&far(b))).unwrap_or_else(|| snap(p.0, p.1))
    }

    /// Is there something here that a wire can end at?
    pub fn joins(&self, p: Point) -> bool {
        self.sheet.items.iter().any(|i| match i {
            Item::Wire(a, b) => quarter_schematic::on_wire(p, *a, *b),
            Item::Flag(q, _) => *q == p,
            Item::Part(x) => x.pins().contains(&p),
            _ => false,
        })
    }

    /// Where three or more ends meet, which is drawn as a dot.
    pub fn joints(&self) -> Vec<Point> {
        let mut ends: std::collections::HashMap<Point, usize> = std::collections::HashMap::new();
        let wires: Vec<_> = self.sheet.wires().map(|(_, a, b)| (a, b)).collect();
        for (a, b) in &wires {
            for p in [a, b] {
                *ends.entry(*p).or_default() += 1;
            }
        }
        for (_, p) in self.sheet.parts() {
            for q in p.pins() {
                *ends.entry(q).or_default() += 1;
            }
        }
        let mut out: Vec<Point> = ends
            .into_iter()
            .filter(|(p, n)| n + 2 * wires.iter().filter(|(a, b)| p != a && p != b && quarter_schematic::on_wire(*p, *a, *b)).count() > 2)
            .map(|(p, _)| p)
            .collect();
        out.sort_unstable();
        out
    }

    /// What is picked, to be put down elsewhere or in another drawing: it is a drawing of its own.
    pub fn copy(&self) -> Option<String> {
        (!self.picked.is_empty()).then(|| Sheet { items: self.picked.iter().map(|i| self.sheet.items[*i].clone()).collect(), ..Sheet::default() }.write())
    }

    /// Puts copied parts a little beside where they were, with free names.
    pub fn paste(&mut self, text: &str) -> bool {
        let Ok(s) = Sheet::parse(text) else { return false };
        if self.is_deck() || s.deck_text().is_some() {
            return false;
        }
        self.step();
        let from = self.sheet.items.len();
        for mut i in s.items {
            match &mut i {
                Item::Part(p) => {
                    let prefix: String = symbol(&p.symbol).map_or_else(|| p.name().chars().take(1).collect(), |s| s.prefix.into());
                    let free = self.sheet.free_name(&prefix);
                    p.set("InstName", &free);
                }
                Item::Other(_) => continue,
                _ => {}
            }
            self.sheet.items.push(i);
        }
        self.picked = (from..self.sheet.items.len()).collect();
        // Only the copies: the wires of the first ones stay where they are.
        for i in self.picked.clone() {
            let d = 2 * GRID;
            match &mut self.sheet.items[i] {
                Item::Wire(a, b) => (*a, *b) = ((a.0 + d, a.1 + d), (b.0 + d, b.1 + d)),
                Item::Flag(p, _) | Item::Text { at: p, .. } => *p = (p.0 + d, p.1 + d),
                Item::Part(p) => p.at = (p.at.0 + d, p.at.1 + d),
                Item::Other(_) => {}
            }
        }
        true
    }

    /// Steps the value of a part: its value becomes `{R1_value}` and a line `.step param R1_value list` with half, the
    /// same and twice the value is written below the drawing, so the next run gives one curve for each. Returns the
    /// line. Refused, with the reason, when the value is no plain number or is stepped already.
    pub fn step_value(&mut self, i: usize) -> Result<String, String> {
        let mut new = self.sheet.clone();
        let line = step_part(&mut new, i, None)?;
        self.step();
        self.sheet = new;
        Ok(line)
    }

    /// The command that says what to work out, if the drawing has one.
    pub fn command(&self) -> Option<(usize, &str)> {
        if let Some(text) = self.sheet.deck_text() {
            return text.lines().skip(1).find(|l| analysis(l)).map(|l| (0, l.trim()));
        }
        self.sheet.items.iter().enumerate().find_map(|(i, x)| match x {
            Item::Text { text, command: true, .. } if text.lines().any(|l| [".op", ".tran", ".ac", ".dc"].iter().any(|c| l.trim().to_lowercase().split_whitespace().next() == Some(c))) => Some((i, text.as_str())),
            _ => None,
        })
    }

    /// Writes the `.end` of a netlist that has none. True when it did.
    pub fn end_deck(&mut self) -> bool {
        let Some(text) = self.sheet.deck_text() else { return false };
        if text.lines().skip(1).any(|l| l.trim().eq_ignore_ascii_case(".end")) {
            return false;
        }
        let eol = if text.contains("\r\n") { "\r\n" } else { "\n" };
        let new = self.sheet.with_deck_text(&format!("{}{eol}.end{eol}", text.trim_end()));
        self.sheet = new;
        self.version += 1;
        true
    }

    /// Replaces that command, or writes one below the drawing.
    pub fn set_command(&mut self, line: &str) {
        self.step();
        if let Some(text) = self.sheet.deck_text() {
            // In a netlist the first one is replaced where it stands, and any other is made a comment. Every other line stays.
            let eol = if text.contains("\r\n") { "\r\n" } else { "\n" };
            let mut done = false;
            let mut out: Vec<String> = text.lines().enumerate().map(|(i, l)| match (i > 0 && analysis(l), done) {
                (true, false) => {
                    done = true;
                    line.to_string()
                }
                (true, true) => format!("* {l}"),
                _ => l.to_string(),
            }).collect();
            if !done {
                let end = out.iter().skip(1).position(|l| l.trim().eq_ignore_ascii_case(".end")).map_or(out.len(), |i| i + 1);
                out.insert(end.max(1).min(out.len()), line.to_string());
            }
            let new = self.sheet.with_deck_text(&(out.join(eol) + eol));
            self.sheet = new;
            return;
        }
        match self.command().map(|(i, _)| i) {
            Some(i) => {
                if let Item::Text { text, .. } = &mut self.sheet.items[i] {
                    let keep: Vec<&str> = text.lines().filter(|l| ![".op", ".tran", ".ac", ".dc"].iter().any(|c| l.trim().to_lowercase().split_whitespace().next() == Some(c))).collect();
                    *text = std::iter::once(line).chain(keep).collect::<Vec<_>>().join("\n");
                }
            }
            None => {
                let (l, _, _, b) = self.sheet.bounds().unwrap_or((0, 0, 0, 0));
                self.sheet.items.push(Item::Text { at: (l / GRID * GRID, b / GRID * GRID + 3 * GRID), text: line.into(), command: true, look: "Left 2".into() });
            }
        }
    }
}

/// Whether a line says what to work out.
fn analysis(line: &str) -> bool {
    line.split_whitespace().next().is_some_and(|k| [".op", ".tran", ".ac", ".dc"].iter().any(|c| k.eq_ignore_ascii_case(c)))
}

/// Steps a part of a sheet: its value becomes a parameter, and a line below the drawing gives that parameter each of the
/// values, or half, the same and twice its own when none are given. The sheet is unchanged when it is refused.
pub fn step_part(sheet: &mut Sheet, i: usize, values: Option<&[f64]>) -> Result<String, String> {
    let Some(Item::Part(p)) = sheet.items.get(i) else { return Err("Pick a part first.".into()) };
    let (name, value) = (p.name().to_string(), p.value().trim().to_string());
    if value.starts_with('{') {
        return Err(format!("{name} is stepped already: its value is {value}."));
    }
    let Some(v) = Some(&value).filter(|t| plain_number(t)).and_then(|t| quarter_spice::parse_number(t)).filter(|v| v.is_finite() && *v > 0.) else {
        return Err(format!("{name} has no plain number to step{}.", if value.is_empty() { String::new() } else { format!(": {value}") }));
    };
    let own = [v / 2., v, v * 2.];
    let param = format!("{}_value", name.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>());
    let line = format!(".step param {param} list {}", values.map_or_else(|| own.iter().map(|v| spice_number(*v)).collect::<Vec<_>>(), |v| v.iter().map(|v| format!("{v:e}")).collect()).join(" "));
    if let Some(Item::Part(p)) = sheet.items.get_mut(i) {
        match p.attrs.iter_mut().find(|(k, _)| k == "Value") {
            Some(a) => a.1 = format!("{{{param}}}"),
            None => p.attrs.push(("Value".into(), format!("{{{param}}}"))),
        }
    }
    write_below(sheet, &line);
    Ok(line)
}

/// Writes a command below the drawing.
pub fn write_below(sheet: &mut Sheet, line: &str) {
    let (l, _, _, b) = sheet.bounds().unwrap_or((0, 0, 0, 0));
    sheet.items.push(Item::Text { at: (l / GRID * GRID, b / GRID * GRID + 5 * GRID), text: line.into(), command: true, look: "Left 2".into() });
}

/// A value that is one number with a scale and a unit, such as `10k`, `4.7uF` or `1e3`: not a model name such as
/// `2N2222`, which SPICE would read as 2n.
pub(crate) fn plain_number(t: &str) -> bool {
    let b = t.trim().as_bytes();
    let mut i = usize::from(b.first().is_some_and(|c| *c == b'+' || *c == b'-'));
    let start = i;
    while i < b.len() && (b[i].is_ascii_digit() || b[i] == b'.') {
        i += 1;
    }
    if i == start {
        return false;
    }
    if i + 1 < b.len() && (b[i] == b'e' || b[i] == b'E') && (b[i + 1].is_ascii_digit() || ((b[i + 1] == b'+' || b[i + 1] == b'-') && b.get(i + 2).is_some_and(u8::is_ascii_digit))) {
        i += 2;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
    }
    b[i..].iter().all(|c| c.is_ascii_alphabetic() || *c == 0xC2 || *c == 0xB5 || *c == 0xCE || *c == 0xA9)
}

/// A number as SPICE writes it: `500`, `1k`, `2.2Meg`, `4.7u`.
pub fn spice_number(v: f64) -> String {
    spice_number_to(v, 4)
}

/// The same with this many digits behind the point, for a value that was worked out: `1.234567k`.
pub fn spice_number_to(v: f64, places: usize) -> String {
    const UNITS: [(f64, &str); 9] = [(1e12, "T"), (1e9, "G"), (1e6, "Meg"), (1e3, "k"), (1., ""), (1e-3, "m"), (1e-6, "u"), (1e-9, "n"), (1e-12, "p")];
    let a = v.abs();
    let (scale, unit) = UNITS.iter().copied().find(|(s, _)| a >= *s * 0.999_999).unwrap_or((1e-15, "f"));
    let n = format!("{:.places$}", v / scale);
    let n = n.trim_end_matches('0').trim_end_matches('.');
    format!("{n}{unit}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_click_that_moves_nothing_keeps_redo() {
        let mut d = rc();
        d.picked = [2].into();
        assert_eq!(d.delete(), 1);
        assert!(d.undo());
        d.step();
        d.drop_empty_step();
        assert!(d.redo(), "audit M5: redo is still there after a click on a part");
    }

    #[test]
    fn a_part_value_is_stepped_to_half_the_same_and_double() {
        let mut d = rc();
        let i = 2;
        if let Item::Part(p) = &mut d.sheet.items[i] {
            p.attrs.retain(|(k, _)| k != "Value");
            p.attrs.push(("Value".into(), "10k".into()));
        }
        let name = match &d.sheet.items[i] { Item::Part(p) => p.name().to_string(), _ => unreachable!() };
        let line = d.step_value(i).unwrap();
        assert_eq!(line, format!(".step param {name}_value list 5k 10k 20k"));
        assert!(matches!(&d.sheet.items[i], Item::Part(p) if p.value() == format!("{{{name}_value}}")));
        assert!(d.sheet.items.iter().any(|x| matches!(x, Item::Text { text, command: true, .. } if *text == line)));
        assert!(d.step_value(i).unwrap_err().contains("stepped already"));
        assert!(d.undo());
        assert!(matches!(&d.sheet.items[i], Item::Part(p) if p.value() == "10k"), "one undo takes it all back");
    }

    #[test]
    fn a_netlist_keeps_its_lines_when_its_run_is_changed() {
        let mut d = Desk::open(Sheet::deck("t\r\n.tran 1u 5m\r\nR1 a 0 1k\r\n.ac dec 10 1 1k\r\n.end\r\n"));
        assert_eq!(d.command(), Some((0, ".tran 1u 5m")));
        d.set_command(".op");
        assert_eq!(d.sheet.deck_text(), Some("t\r\n.op\r\nR1 a 0 1k\r\n* .ac dec 10 1 1k\r\n.end\r\n"));
        let mut d = Desk::open(Sheet::deck("t\nR1 a 0 1k\n.end\n"));
        d.set_command(".tran 1m");
        assert_eq!(d.sheet.deck_text(), Some("t\nR1 a 0 1k\n.tran 1m\n.end\n"));
        // Saved, it has its .end, once.
        let mut e = Desk::open(Sheet::deck("t\r\nR1 a 0 1k"));
        assert!(e.end_deck() && !e.end_deck());
        assert_eq!(e.sheet.deck_text(), Some("t\r\nR1 a 0 1k\r\n.end\r\n"));
        // Nothing is drawn into it, and it is not deleted as a part would be.
        d.picked = [0].into();
        assert!(d.place("res", (0, 0), Turn::default()).is_none() && d.delete() == 0 && !d.paste("Version 4\nWIRE 0 0 16 0\n"));
        d.wire((0, 0), (16, 0));
        assert_eq!(d.sheet.items.len(), 1);
    }

    #[test]
    fn a_value_that_is_no_number_is_not_stepped() {
        let mut d = rc();
        if let Item::Part(p) = &mut d.sheet.items[2] {
            p.attrs.retain(|(k, _)| k != "Value");
            p.attrs.push(("Value".into(), "2N2222".into()));
        }
        assert!(d.step_value(2).unwrap_err().contains("no plain number"));
        for (t, ok) in [("10k", true), ("4.7uF", true), ("1e3", true), ("2.2Meg", true), ("2N2222", false), ("{R}", false), ("", false), ("1k2", false)] {
            assert_eq!(plain_number(t), ok, "{t}");
        }
    }

    #[test]
    fn numbers_are_written_as_spice_writes_them() {
        assert_eq!(spice_number(500.), "500");
        assert_eq!(spice_number(5000.), "5k");
        assert_eq!(spice_number(2.2e6), "2.2Meg");
        assert_eq!(spice_number(4.7e-6), "4.7u");
        assert_eq!(spice_number(1e-9), "1n");
        assert_eq!(spice_number(50e-12), "50p");
    }

    #[test]
    fn the_stepped_line_gives_three_runs_in_the_simulator() {
        let (levels, _, refused) = quarter_spice::step::read("t\nV1 a 0 5\nR1 a out {R1_value}\nR2 out 0 1k\n.step param R1_value list 5k 10k 20k\n.op\n");
        assert!(refused.is_empty(), "{refused:?}");
        assert_eq!(quarter_spice::step::runs(&levels).len(), 3);
    }

    fn rc() -> Desk {
        let mut d = Desk::default();
        d.place("res", (0, 0), Turn::default());
        d.place("cap", (0, 160), Turn::default());
        d.wire((16, 96), (16, 160));
        d
    }

    #[test]
    fn a_moved_part_keeps_its_wires() {
        let mut d = rc();
        d.picked = [2].into();
        assert!(matches!(d.sheet.items[2], Item::Part(_)));
        let text = d.sheet.write();
        d.step();
        d.move_by((32, 16));
        d.straighten();
        let n = quarter_schematic::nets(&d.sheet);
        assert_eq!(n.at((16, 96)).unwrap().name, n.at((48, 176)).unwrap().name, "{}", d.sheet.write());
        assert!(d.sheet.wires().all(|(_, a, b)| a.0 == b.0 || a.1 == b.1), "wires stay straight");
        assert!(d.undo());
        assert_eq!(d.sheet.write(), text);
        assert!(d.redo() && !d.redo());
    }

    /// R1 passes over the end of a wire of R2. It took that wire along, and pulled it away from R2 when it was dragged back.
    #[test]
    fn a_drag_over_other_wires_leaves_them_alone() {
        let mut d = Desk::default();
        d.place("res", (0, 0), Turn::default());
        d.place("res", (96, 0), Turn::default());
        d.wire((112, 96), (112, 160));
        let first = d.sheet.parts().next().unwrap().0;
        d.picked = [first].into();
        let was = d.sheet.clone();
        d.step();
        for by in [(48, 0), (96, 0), (96, 16)] {
            d.drag_to(by);
        }
        let others = |s: &Sheet| s.items.iter().enumerate().filter(|(i, _)| *i != first).map(|(_, x)| x.clone()).collect::<Vec<_>>();
        assert_eq!(others(&d.sheet), others(&was));
        d.drag_to((0, 0));
        assert_eq!(d.sheet, was);
    }

    #[test]
    fn names_are_free_and_a_copy_has_its_own() {
        let mut d = rc();
        d.picked = d.inside((-10., -10.), (60., 300.));
        assert_eq!(d.picked.len(), 3);
        let t = d.copy().unwrap();
        assert!(d.paste(&t));
        let names: Vec<_> = d.sheet.parts().map(|(_, p)| p.name().to_string()).collect();
        assert_eq!(names, ["R1", "C1", "R2", "C2"]);
        assert_eq!(d.picked.len(), 3);
        assert!(!d.paste("not a drawing"));
        assert_eq!(d.delete(), 3);
        assert_eq!(d.sheet.parts().count(), 2);
    }

    #[test]
    fn turning_stays_on_the_grid_and_comes_around() {
        let mut d = rc();
        d.picked = [1].into();
        let was = d.sheet.clone();
        for _ in 0..4 {
            d.turn(Turn::next);
            let Item::Part(p) = &d.sheet.items[1] else { unreachable!() };
            assert!(p.pins().iter().all(|q| q.0 % 16 == 0 && q.1 % 16 == 0));
        }
        assert_eq!(d.sheet, was);
    }

    #[test]
    fn what_is_under_the_pointer() {
        let mut d = rc();
        assert_eq!(d.at((16., 50.), 5.), Some(1));
        assert_eq!(d.at((18., 130.), 5.), Some(3));
        assert_eq!(d.at((300., 130.), 5.), None);
        assert_eq!(snap(25., -9.), (32, -16));
        assert_eq!((d.magnet((24., 105.), 20.), d.magnet((24., 130.), 5.)), ((16, 96), (32, 128)));
        assert!(d.joins((16, 128)) && !d.joins((32, 128)));
        assert_eq!(d.joints(), vec![]);
        d.wire((16, 128), (96, 128));
        assert_eq!(d.joints(), vec![(16, 128)]);
    }

    #[test]
    fn the_command_is_replaced_and_the_rest_of_its_text_stays() {
        let mut d = rc();
        assert_eq!(d.command(), None);
        d.set_command(".tran 5m");
        assert_eq!(d.command().map(|c| c.1.to_string()), Some(".tran 5m".into()));
        if let Some(Item::Text { text, .. }) = d.sheet.items.last_mut() {
            text.push_str("\n.param r=1k");
        }
        d.set_command(".op");
        assert_eq!(d.command().map(|c| c.1.to_string()), Some(".op\n.param r=1k".into()));
        assert!(d.is_dirty());
        d.mark_saved();
        assert!(!d.is_dirty());
    }
}
