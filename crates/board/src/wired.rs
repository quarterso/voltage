//! What is joined to what in a KiCad schematic, over all of its sheets: the parts with their pins, and the nets. It
//! follows wires, junctions, labels, power signs and the pins of sheets, as KiCad does (apps/voltage/tests/kicad_wired.rs holds
//! it against KiCad's own netlists). Buses are not followed, and [`Wired::buses`] says when there is one.

use std::collections::{HashMap, HashSet};

pub use crate::node::At;
use crate::node::{Node, parse};
use crate::parts::EIGHT;

#[derive(Debug, Clone, Default)]
pub struct Pin {
    pub number: String,
    pub name: String,
    pub at: At,
    pub net: usize,
    /// It takes power, so as a hidden pin or on a power sign it names its net.
    pub feeds: bool,
    pub hidden: bool,
    /// What KiCad calls it: "passive", "input", "power_out".
    pub kind: String,
}

/// One unit of a part, as it stands on one sheet.
#[derive(Debug, Clone, Default)]
pub struct Unit {
    pub name: String,
    /// Its own number in the file.
    pub id: String,
    /// "Device:R".
    pub kind: String,
    pub value: String,
    pub unit: i64,
    pub fields: Vec<(String, String)>,
    pub pins: Vec<Pin>,
    pub sheet: usize,
    pub at: At,
    /// Not fitted, or taken out of simulations by the person.
    pub left_out: bool,
    /// Not fitted: it is in the schematic and on no board that is made.
    pub dnp: bool,
    /// Its symbol has more units, so KiCad calls this one "U1B" in the names that it gives to nets.
    pub several: bool,
    /// It is in the schematic and not on the board, so a netlist does not list it.
    pub off_board: bool,
}

impl Unit {
    pub fn field(&self, name: &str) -> &str {
        self.fields.iter().find(|f| f.0 == name).map_or("", |f| f.1.as_str())
    }

    pub fn pin(&self, names: &[&str]) -> Option<&Pin> {
        names.iter().find_map(|n| self.pins.iter().find(|p| p.name.eq_ignore_ascii_case(n)))
    }

    pub fn number(&self, number: &str) -> Option<&Pin> {
        self.pins.iter().find(|p| p.number == number)
    }
}

#[derive(Debug, Clone, Default)]
pub struct Net {
    /// The name as a netlist has it, where a stroke that belongs to a name is "{slash}".
    pub written: String,
    /// As KiCad would call it: the power sign or global label first, then a label with its sheet, then nothing.
    pub name: String,
    /// The name is one that holds for all sheets: a power sign or a global label.
    pub global: bool,
    /// A power sign gave the name.
    pub power: bool,
}

/// A piece of wire on a sheet.
#[derive(Debug, Clone, Copy)]
pub struct Wire {
    pub sheet: usize,
    pub from: At,
    pub to: At,
    pub net: usize,
}

/// A name on a wire.
#[derive(Debug, Clone)]
pub struct Label {
    pub sheet: usize,
    pub at: At,
    pub name: String,
    pub net: usize,
    /// It can join what stands on another sheet.
    pub leads: bool,
    pub global: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Wired {
    pub units: Vec<Unit>,
    /// Power signs, and the flags that say where power comes in. Their value is the name of the net.
    pub signs: Vec<Unit>,
    pub labels: Vec<Label>,
    /// Pins of the boxes that stand for other sheets.
    pub doors: Vec<(usize, At, usize)>,
    /// Places that a person marked as joined to nothing.
    pub crosses: Vec<(usize, At, usize)>,
    pub dots: Vec<(usize, At)>,
    pub nets: Vec<Net>,
    pub wires: Vec<Wire>,
    /// What is written on the sheets: the place and the words.
    pub texts: Vec<(usize, At, String)>,
    /// The sheets, by the names a person gave them: "/", "/Power/".
    pub sheets: Vec<String>,
    /// The same sheets by the numbers that KiCad gives them, "/" for the first: a netlist finds a part by them.
    pub paths: Vec<String>,
    /// At least one wire is a bus. What only a bus joins is not joined here.
    pub buses: bool,
    /// A label or a sheet pin names the lines of a bus, `D[0..7]` or `{SDA SCL}`. Only then does a bus join nets: KiCad takes
    /// a bus without such a name for a drawing, and the labels on its wires join by themselves.
    pub bus_names: bool,
    /// Parts whose symbol is not in the file: their pins are not known, so they are in no net.
    pub lost: Vec<String>,
}

/// More sheets than any board has. A file that shows itself as its own sheet would never end.
const MOST_SHEETS: usize = 500;

fn top(g: &mut [usize], mut i: usize) -> usize {
    while g[i] != i {
        g[i] = g[g[i]];
        i = g[i];
    }
    i
}

/// How a symbol stands on the sheet: turned by quarters against the clock, and then mirrored.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Lie {
    pub at: At,
    pub turn: u8,
    /// 'x' turns up to down, 'y' left to right, ' ' neither.
    pub flip: char,
}

impl Lie {
    pub fn of(n: &Node) -> Lie {
        let turn = n.one("at").map_or(0, |a| a.at(3).parse::<f64>().unwrap_or(0.) as i64).rem_euclid(360) / 90;
        Lie { at: n.spot(), turn: turn as u8, flip: n.one("mirror").and_then(|m| m.at(1).chars().next()).unwrap_or(' ') }
    }

    /// A place of the library on the sheet. In the library y goes up.
    pub fn on(&self, (x, y): At) -> At {
        let (x, y) = (x, -y);
        let (x, y) = match self.turn { 0 => (x, y), 1 => (y, -x), 2 => (-x, -y), _ => (-y, x) };
        let (x, y) = match self.flip { 'x' => (x, -y), 'y' => (-x, y), _ => (x, y) };
        (self.at.0 + x, self.at.1 + y)
    }

    /// A quarter more against the clock, as it is seen.
    pub fn turned(self) -> Lie {
        Lie { turn: if self.flip == ' ' { (self.turn + 1) % 4 } else { (self.turn + 3) % 4 }, ..self }
    }

    pub fn flipped(self, axis: char) -> Lie {
        match self.flip {
            ' ' => Lie { flip: axis, ..self },
            f if f == axis => Lie { flip: ' ', ..self },
            // Both ways is half a turn.
            _ => Lie { flip: ' ', turn: (self.turn + 2) % 4, ..self },
        }
    }
}

/// The units of a symbol in the library that stand on the sheet: "R_0_1" is the unit, where 0 is all of them, and the
/// way it is drawn.
pub fn pieces<'b, 'a>(def: &'b Node<'a>, unit: i64, style: i64) -> impl Iterator<Item = &'b Node<'a>> {
    def.all("symbol").filter(move |part| {
        let mut tail = part.at(1).rsplitn(3, '_');
        let mut count = || tail.next().and_then(|x| x.parse::<i64>().ok()).unwrap_or(0);
        let (s, k) = (count(), count());
        (k == 0 || k == unit) && (s == 0 || s == style)
    })
}

/// What can be joined: a place on a sheet, or a name, on one sheet or on all of them.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Key {
    Place(usize, At),
    Name(Option<usize>, String),
}

#[derive(Default)]
struct Joined {
    of: HashMap<Key, usize>,
    group: Vec<usize>,
}

impl Joined {
    fn key(&mut self, k: Key) -> usize {
        let n = self.group.len();
        let i = *self.of.entry(k).or_insert(n);
        if i == n {
            self.group.push(n);
        }
        i
    }

    fn join(&mut self, a: Key, b: Key) {
        let (a, b) = (self.key(a), self.key(b));
        let (a, b) = (top(&mut self.group, a), top(&mut self.group, b));
        self.group[b] = a;
    }
}

/// KiCad writes some signs of a name as a word, and not always: "VPP{slash}MCLR" is "VPP/MCLR".
pub fn plain(name: &str) -> String {
    if !name.contains('{') {
        return name.into();
    }
    [("{slash}", "/"), ("{backslash}", "\\"), ("{lt}", "<"), ("{gt}", ">"), ("{colon}", ":"), ("{dblquote}", "\""), ("{space}", " "), ("{tab}", " "), ("{return}", " ")].iter().fold(name.to_string(), |s, (a, b)| s.replace(a, b))
}

/// Strictly between the ends of a straight piece of wire.
pub fn between(p: At, a: At, b: At) -> bool {
    let (ab, ap) = ((b.0 - a.0, b.1 - a.1), (p.0 - a.0, p.1 - a.1));
    i128::from(ab.0) * i128::from(ap.1) == i128::from(ab.1) * i128::from(ap.0)
        && p != a
        && p != b
        && (a.0.min(b.0)..=a.0.max(b.0)).contains(&p.0)
        && (a.1.min(b.1)..=a.1.max(b.1)).contains(&p.1)
}

struct Sheet<'a> {
    root: &'a Node<'a>,
    /// The folder of its file, "" for that of the first one.
    folder: String,
    /// "/uuid/uuid", as the parts of the sheet name it.
    path: String,
    name: String,
    /// Its name in the names of nets, where a stroke that belongs to it is "{slash}".
    written: String,
}

fn beside(folder: &str, file: &str) -> String {
    if folder.is_empty() { file.into() } else { format!("{folder}/{file}") }
}

/// Whether a name stands for the lines of a bus: `D[0..7]`, or a list in braces. `~{RESET}` is a line over the name, and
/// `${NAME}` a text variable.
fn of_bus(name: &str) -> bool {
    let range = name.split('[').skip(1).any(|r| r.split_once(']').and_then(|(r, _)| r.split_once("..")).is_some_and(|(a, b)| [a, b].iter().all(|n| !n.is_empty() && n.bytes().all(|c| c.is_ascii_digit()))));
    range || name.char_indices().any(|(i, c)| c == '{' && !name[..i].ends_with(['~', '^', '_', '$']))
}

impl Wired {
    /// How many nets a netlist has: those with a pin of a part on the board, and with a name or a second pin of any kind.
    /// A pin that is connected to nothing is no net. Nothing when a bus joins some of them, for buses are not followed.
    pub fn count(&self) -> Option<usize> {
        if self.buses {
            return None;
        }
        let (mut pins, mut listed) = (vec![0; self.nets.len()], vec![false; self.nets.len()]);
        for u in self.units.iter().chain(&self.signs) {
            for p in &u.pins {
                pins[p.net] += 1;
                listed[p.net] |= !u.off_board && !u.name.starts_with('#');
            }
        }
        Some((0..pins.len()).filter(|i| listed[*i] && (pins[*i] > 1 || !self.nets[*i].name.is_empty())).count())
    }

    /// The name that each net has on a board, letter by letter as KiCad gives it: a board and its schematic are the same
    /// only when these are. A net that nobody named has the name of one of its pins.
    pub fn names(&self) -> Vec<String> {
        let mut pins: Vec<Vec<(&Unit, &Pin)>> = vec![vec![]; self.nets.len()];
        self.units.iter().filter(|u| !u.off_board).for_each(|u| u.pins.iter().for_each(|p| pins[p.net].push((u, p))));
        let mut many: Vec<usize> = pins.iter().map(Vec::len).collect();
        self.signs.iter().flat_map(|s| &s.pins).for_each(|p| many[p.net] += 1);
        // A name that two pins of a unit have does not tell them apart.
        let mut same: HashMap<(&str, i64, &str), usize> = HashMap::new();
        self.units.iter().for_each(|u| u.pins.iter().for_each(|p| *same.entry((&u.name, u.unit, &p.name)).or_default() += 1));
        let slash = |s: &str| plain(s).replace('/', "{slash}");
        (0..pins.len()).map(|i| {
            if !self.nets[i].name.is_empty() {
                return self.nets[i].written.clone();
            }
            let open = many[i] < 2 || self.crosses.iter().any(|c| c.2 == i);
            let called = |(u, p): &(&Unit, &Pin)| {
                let unit = if u.several { (b'A' + (u.unit.clamp(1, 26) - 1) as u8) as char } else { ' ' };
                let who = format!("{}{unit}", u.name).trim_end().to_string();
                match p.name.as_str() {
                    n if n.is_empty() || n == "~" || n == p.number => (true, format!("{}-Pad{}", u.name, p.number)),
                    n if open || same[&(u.name.as_str(), u.unit, n)] > 1 => (true, format!("{who}-{}-Pad{}", slash(n), p.number)),
                    n => (false, format!("{who}-{}", slash(n))),
                }
            };
            pins[i].iter().map(called).min().map_or(String::new(), |(_, n)| format!("{}-({n})", if open { "unconnected" } else { "Net" }))
        }).collect()
    }
}

/// Reads a schematic with all its sheets. `file` is the text of the first one, and `open` gives the others by their
/// names, seen from its folder.
pub fn read(file: &str, open: &dyn Fn(&str) -> Option<String>) -> Result<Wired, String> {
    // The texts first: the trees only borrow them.
    let mut texts: Vec<(String, String)> = vec![(String::new(), file.to_string())];
    let mut k = 0;
    while k < texts.len() {
        let folder = texts[k].0.rsplit_once('/').map_or(String::new(), |f| f.0.to_string());
        let root = parse(&texts[k].1).map_err(|e| if k == 0 { e } else { format!("the sheet {}: {e}", texts[k].0) })?;
        if root.name() != "kicad_sch" {
            return Err("it is not a KiCad schematic of version 6 or later".into());
        }
        let more: Vec<String> = root.all("sheet").map(|s| beside(&folder, &s.field(&["Sheetfile", "Sheet file"]))).collect();
        for name in more {
            if !texts.iter().any(|t| t.0 == name) {
                if texts.len() >= MOST_SHEETS {
                    return Err(format!("it has more than {MOST_SHEETS} sheets"));
                }
                let text = open(&name).ok_or_else(|| format!("its sheet {name} is not there"))?;
                texts.push((name, text));
            }
        }
        k += 1;
    }
    let trees = texts.iter().map(|t| parse(&t.1)).collect::<Result<Vec<_>, _>>()?;
    let mut w = Wired::default();
    let mut j = Joined::default();
    let root_id = trees[0].one("uuid").map_or("", |u| u.at(1));
    // Version 6 keeps the names of all parts in the first file.
    let old: HashMap<&str, &Node> = trees[0].one("symbol_instances").map_or(HashMap::new(), |s| s.all("path").map(|p| (p.at(1), p)).collect());
    let mut sheets = vec![Sheet { root: &trees[0], folder: String::new(), path: String::new(), name: "/".into(), written: "/".into() }];
    let mut given: Vec<(usize, Key, String, bool, bool, String, u8)> = vec![];
    let mut k = 0;
    while k < sheets.len() {
        let (root, folder, path, title, above) = (sheets[k].root, sheets[k].folder.clone(), sheets[k].path.clone(), sheets[k].name.clone(), sheets[k].written.clone());
        let version: u32 = root.one("version").and_then(|v| v.at(1).parse().ok()).unwrap_or(0);
        w.sheets.push(title.clone());
        w.paths.push(format!("{path}/"));
        // What is connected in the middle of a wire: labels and junctions. A pin needs a junction there, as in KiCad.
        let mut ends: Vec<At> = vec![];
        let mut wires: Vec<(At, At)> = vec![];
        let lib: HashMap<&str, &Node> = root.one("lib_symbols").map_or(HashMap::new(), |l| l.all("symbol").map(|s| (s.at(1), s)).collect());
        for n in root.items() {
            match n.name() {
                "wire" => {
                    let p: Vec<At> = n.one("pts").map_or(vec![], |p| p.all("xy").map(|q| (q.step(1), q.step(2))).collect());
                    wires.extend(p.windows(2).map(|s| (s[0], s[1])));
                }
                "bus" | "bus_entry" => w.buses = true,
                "junction" => {
                    ends.push(n.spot());
                    w.dots.push((k, n.spot()));
                }
                "no_connect" => {
                    w.crosses.push((k, n.spot(), 0));
                }
                "label" | "hierarchical_label" | "global_label" => {
                    let (at, name) = (n.spot(), plain(n.at(1)));
                    ends.push(at);
                    w.bus_names |= of_bus(&name);
                    let all = n.name() == "global_label";
                    w.labels.push(Label { sheet: k, at, name: name.clone(), net: 0, leads: n.name() != "label", global: all });
                    let key = Key::Name((!all).then_some(k), name.clone());
                    j.join(Key::Place(k, at), key.clone());
                    // On one sheet a label is the net of every power sign and global label of its name.
                    j.join(Key::Name(Some(k), name.clone()), key.clone());
                    let written = name.replace('/', "{slash}");
                    given.push((k, key, if all { name } else { format!("{title}{name}") }, all, false, if all { written } else { format!("{above}{written}") }, if all { 0 } else if n.name() == "label" { 3 } else { 4 }));
                }
                "text" => w.texts.push((k, n.spot(), n.at(1).replace("\\n", "\n"))),
                "sheet" => {
                    if sheets.len() >= MOST_SHEETS {
                        return Err(format!("it has more than {MOST_SHEETS} sheets"));
                    }
                    let file = beside(&folder, &n.field(&["Sheetfile", "Sheet file"]));
                    let Some(i) = texts.iter().position(|t| t.0 == file) else { continue };
                    let id = n.one("uuid").map_or("", |u| u.at(1));
                    let child = sheets.len();
                    sheets.push(Sheet { root: &trees[i], folder: file.rsplit_once('/').map_or(String::new(), |f| f.0.into()), path: format!("{path}/{id}"), name: format!("{title}{}/", n.field(&["Sheetname", "Sheet name"])), written: format!("{above}{}/", plain(&n.field(&["Sheetname", "Sheet name"])).replace('/', "{slash}")) });
                    for p in n.all("pin") {
                        let at = p.spot();
                        w.bus_names |= of_bus(&plain(p.at(1)));
                        w.doors.push((k, at, 0));
                        j.join(Key::Place(k, at), Key::Name(Some(child), plain(p.at(1))));
                    }
                }
                "symbol" => {
                    let unit = part(n, k, &path, root_id, &old, &lib);
                    let Some((unit, power)) = unit else {
                        w.lost.push(n.field(&["Reference"]));
                        continue;
                    };
                    if let Some(local) = power {
                        let mut unit = unit;
                        // Files from KiCad 6 can leave the value empty. Then the pin has the name.
                        if unit.value.is_empty() {
                            unit.value = unit.pins.iter().find(|p| p.feeds && !matches!(p.name.as_str(), "" | "~")).map_or(String::new(), |p| plain(&p.name));
                        }
                        let unit = unit;
                        // Up to the format of KiCad 7 a hidden pin with a name is the name of the net, and not the value.
                        let called = unit.pins.iter().find(|p| version < EIGHT && p.feeds && p.hidden && !matches!(p.name.as_str(), "" | "~")).map_or(unit.value.clone(), |p| plain(&p.name));
                        // A flag that only says "power comes in here" has a pin that gives, and names nothing.
                        for p in unit.pins.iter().filter(|p| p.feeds && !unit.value.is_empty()) {
                            let key = Key::Name(local.then_some(k), called.clone());
                            j.join(Key::Place(k, p.at), key.clone());
                            j.join(Key::Name(Some(k), called.clone()), key.clone());
                            given.push((k, key, called.clone(), true, true, called.replace('/', "{slash}"), if local { 2 } else { 1 }));
                        }
                        unit.pins.iter().for_each(|p| _ = j.key(Key::Place(k, p.at)));
                        w.signs.push(unit);
                    } else {
                        for p in &unit.pins {
                            j.key(Key::Place(k, p.at));
                            // A hidden power pin of a part is on the net of its name, without a wire.
                            if p.hidden && p.feeds {
                                let key = Key::Name(None, p.name.clone());
                                j.join(Key::Place(k, p.at), key.clone());
                                given.push((k, key, p.name.clone(), true, true, plain(&p.name).replace('/', "{slash}"), 1));
                            }
                        }
                        w.units.push(unit);
                    }
                }
                _ => {}
            }
        }
        for (a, b) in &wires {
            j.join(Key::Place(k, *a), Key::Place(k, *b));
            for p in ends.iter().filter(|p| between(**p, *a, *b)) {
                j.join(Key::Place(k, *a), Key::Place(k, *p));
            }
            w.wires.push(Wire { sheet: k, from: *a, to: *b, net: 0 });
        }
        k += 1;
    }
    // Numbers for the nets, and their names.
    let mut number: HashMap<usize, usize> = HashMap::new();
    let mut net = |j: &mut Joined, nets: &mut Vec<Net>, key: Key| {
        let i = j.key(key);
        let t = top(&mut j.group, i);
        *number.entry(t).or_insert_with(|| {
            nets.push(Net::default());
            nets.len() - 1
        })
    };
    let mut shut: HashSet<(usize, At)> = HashSet::new();
    for u in &mut w.units {
        for p in &mut u.pins {
            p.net = net(&mut j, &mut w.nets, Key::Place(u.sheet, p.at));
            // Pins that are joined to nothing inside the part stay apart, also where they lie on each other.
            if p.kind == "no_connect" && !shut.insert((u.sheet, p.at)) {
                let i = j.key(Key::Place(u.sheet, p.at));
                let t = top(&mut j.group, i);
                if (0..j.group.len()).filter(|k| top(&mut j.group, *k) == t).count() == 1 {
                    w.nets.push(Net::default());
                    p.net = w.nets.len() - 1;
                }
            }
        }
    }
    for s in &mut w.wires {
        s.net = net(&mut j, &mut w.nets, Key::Place(s.sheet, s.from));
    }
    for u in &mut w.signs {
        for p in &mut u.pins {
            p.net = net(&mut j, &mut w.nets, Key::Place(u.sheet, p.at));
        }
    }
    for l in &mut w.labels {
        l.net = net(&mut j, &mut w.nets, Key::Place(l.sheet, l.at));
    }
    for c in &mut w.crosses {
        c.2 = net(&mut j, &mut w.nets, Key::Place(c.0, c.1));
    }
    for d in &mut w.doors {
        d.2 = net(&mut j, &mut w.nets, Key::Place(d.0, d.1));
    }
    // A power sign before a global label, before a label; then the sheet that is higher up, then the alphabet.
    given.sort_by(|a, b| (!a.4, !a.3, w.sheets[a.0].matches('/').count(), &a.2).cmp(&(!b.4, !b.3, w.sheets[b.0].matches('/').count(), &b.2)));
    for (_, key, name, global, power, ..) in &given {
        let n = net(&mut j, &mut w.nets, key.clone());
        if w.nets[n].name.is_empty() {
            w.nets[n] = Net { name: name.clone(), global: *global, power: *power, ..Net::default() };
        }
    }
    // A netlist has another order, which KiCad's manual gives: global label, power symbol, label, hierarchical label.
    given.sort_by(|a, b| (a.6, w.sheets[a.0].matches('/').count(), &a.5).cmp(&(b.6, w.sheets[b.0].matches('/').count(), &b.5)));
    for (_, key, .., written, _) in given {
        let n = net(&mut j, &mut w.nets, key);
        if w.nets[n].written.is_empty() {
            w.nets[n].written = written;
        }
    }
    Ok(w)
}

/// One symbol of a sheet. The second is for a power sign: whether its name holds only for this sheet.
fn part(n: &Node, sheet: usize, path: &str, root_id: &str, old: &HashMap<&str, &Node>, lib: &HashMap<&str, &Node>) -> Option<(Unit, Option<bool>)> {
    let id = n.one("lib_name").or_else(|| n.one("lib_id")).map_or("", |l| l.at(1));
    let def = *lib.get(id)?;
    // The same sheet can be used twice, and then its parts have another name each time.
    let here = format!("/{root_id}{path}");
    let now = n.one("instances").and_then(|i| i.all("project").flat_map(|p| p.all("path")).find(|p| p.at(1) == here));
    let then = format!("{path}/{}", n.one("uuid").map_or("", |u| u.at(1)));
    let place = now.or_else(|| old.get(then.as_str()).copied());
    let said = |what: &str| place.and_then(|p| p.one(what)).map(|r| r.at(1).to_string()).filter(|r| !r.is_empty());
    let unit = said("unit").or_else(|| n.one("unit").map(|u| u.at(1).into())).and_then(|u| u.parse().ok()).unwrap_or(1);
    let style: i64 = n.one("convert").or_else(|| n.one("body_style")).and_then(|u| u.at(1).parse().ok()).unwrap_or(1);
    let fields: Vec<(String, String)> = n.all("property").map(|p| (p.at(1).to_string(), p.at(2).to_string())).collect();
    let mut u = Unit {
        name: said("reference").unwrap_or_else(|| n.field(&["Reference"])),
        id: n.uuid().into(),
        kind: n.one("lib_id").map_or("", |l| l.at(1)).into(),
        value: plain(&n.field(&["Value"])),
        unit,
        fields,
        sheet,
        at: n.spot(),
        dnp: n.yes("dnp"),
        left_out: n.yes("dnp") || n.yes("exclude_from_sim"),
        several: def.all("symbol").filter_map(|s| s.at(1).rsplit('_').nth(1)?.parse::<i64>().ok()).any(|k| k > 1),
        off_board: n.one("on_board").is_some_and(|b| b.at(1) == "no"),
        pins: vec![],
    };
    let lie = Lie::of(n);
    for part in pieces(def, unit, style) {
        for p in part.all("pin") {
            let text = |what: &str| p.one(what).map_or(String::new(), |t| t.at(1).to_string());
            u.pins.push(Pin { number: text("number"), name: text("name"), at: lie.on(p.spot()), net: 0, feeds: p.at(1) == "power_in", hidden: p.hidden(), kind: p.at(1).into() });
        }
    }
    let power = def.one("power").map(|p| p.at(1) == "local");
    Some((u, power))
}
