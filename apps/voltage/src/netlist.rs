//! `voltage netlist SCHEMATIC.kicad_sch --to BOARD.net`: the parts and nets of a KiCad schematic, as the netlist file that
//! KiCad's board editor imports (File, Import, Netlist).
//!
//! The file is read back before anybody is told that it was written: every part with its value and footprint, every net and
//! every pin. What a board would miss is said: a pin that is joined to nothing, a part without a footprint, a part that is not
//! on the board. When the file would be wrong, nothing is written: two parts of one reference would become one part, and what
//! only a bus joins would be apart.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
use std::path::{Path, PathBuf};

use quarter_board::node::{parse, quoted, Node};
use serde_json::json;

use crate::board_check::{find, order, sheets, sorted};
use crate::wired::Wired;

pub const USAGE: &str = "usage: voltage netlist SCHEMATIC.kicad_sch|PROJECT [--to BOARD.net] [--force] [--json]\n         the parts and nets of a KiCad schematic with its sheets, written as the netlist that KiCad's PCB editor imports, and read back; exit codes: 0 fine, 2 could not run, 3 something is missing or wrong (a pin joined to nothing, no footprint; with two parts of one reference nothing is written), 5 something could not be followed";

/// A pin of a part, as a net lists it.
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Pin {
    pub part: String,
    pub pin: String,
    /// Its name: "VDD". Empty when it has none.
    pub function: String,
    /// "passive", "input", with "+no_connect" behind it when it is marked as joined to nothing.
    pub kind: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Part {
    pub name: String,
    pub value: String,
    pub footprint: String,
    /// "Device:R".
    pub symbol: String,
    /// The sheet by its name, and by its number.
    pub sheet: String,
    pub path: String,
    /// The numbers of its units in the file.
    pub ids: Vec<String>,
    pub dnp: bool,
    pub fields: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Netlist {
    pub parts: Vec<Part>,
    pub nets: BTreeMap<String, Vec<Pin>>,
}

/// What a person has to know about a netlist.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Findings {
    /// These make a wrong file, so none is written.
    pub twice: Vec<String>,
    pub unnumbered: Vec<String>,
    pub one_name: Vec<String>,
    pub torn: Vec<String>,
    /// These cannot be followed, so none is written either.
    pub lost: Vec<String>,
    pub buses: bool,
    /// These are in the file as they are, and are said.
    pub no_footprint: Vec<String>,
    pub forms: Vec<String>,
    pub open: Vec<String>,
    pub no_value: Vec<String>,
    pub variables: Vec<String>,
    /// Pins that a person marked as joined to nothing.
    pub marked: Vec<String>,
    pub aside: Vec<String>,
    pub dnp: Vec<String>,
}

impl Findings {
    /// What makes a file wrong, in words.
    pub fn wrong(&self) -> Vec<(&'static str, &[String])> {
        [
            ("More than one part has this reference, so a layout tool would make one part of them", &self.twice),
            ("No reference yet: run voltage annotate first", &self.unnumbered),
            ("Two nets that are not joined have this name, so a layout tool would join them", &self.one_name),
            ("This pin number stands on two different nets", &self.torn),
        ].into_iter().filter(|w| !w.1.is_empty()).map(|(w, l)| (w, l.as_slice())).collect()
    }

    /// Why the nets could not be followed.
    pub fn unfollowed(&self) -> Vec<String> {
        let mut out = vec![];
        if self.buses {
            out.push("The schematic has a bus. Voltage does not follow buses, so what only a bus joins would be missing in the nets".to_string());
        }
        if !self.lost.is_empty() {
            out.push(format!("The file holds no symbol for {}, so the pins are not known", self.lost.join(", ")));
        }
        out
    }

    /// What is in the file and is missing on a board.
    pub fn missing(&self) -> Vec<(&'static str, &[String])> {
        // Where the nets could not be followed, nobody knows whether a pin is joined.
        let followed = !self.buses && self.lost.is_empty();
        [
            ("No footprint, so the layout tool cannot place it", &self.no_footprint),
            ("Its units name different footprints, and the first one was taken", &self.forms),
            ("Pin joined to nothing else, and not marked with a no-connect flag", &self.open),
            ("No value", &self.no_value),
        ].into_iter().filter(|w| !w.1.is_empty() && (followed || !std::ptr::eq(w.1, &self.open))).map(|(w, l)| (w, l.as_slice())).collect()
    }
}

/// A schematic with all its sheets, its netlist, and what is to be said about it.
#[derive(Debug, Clone, Default)]
pub struct Loaded {
    /// The file name of the first sheet.
    pub name: String,
    pub path: PathBuf,
    pub list: Netlist,
    pub found: Findings,
    /// Each sheet file once, the first one first: its name and its bytes.
    pub files: Vec<(String, Vec<u8>)>,
}

/// "[1,3-5]" is how KiCad 10 writes several pins that lie on each other.
pub fn numbers(pin: &str) -> Vec<String> {
    let Some(inside) = pin.strip_prefix('[').and_then(|p| p.strip_suffix(']')) else { return vec![pin.into()] };
    let mut out = vec![];
    for p in inside.split(',').map(str::trim) {
        let cut = |s: &str| s.len() - s.chars().rev().take_while(char::is_ascii_digit).count();
        let range = p.split_once('-').and_then(|(a, b)| {
            let (i, j) = (cut(a), cut(b));
            let (from, to) = (a[i..].parse::<u32>().ok()?, b[j..].parse::<u32>().ok()?);
            (a[..i] == b[..j] && from <= to && to - from < 5000).then(|| (from..=to).map(|n| format!("{}{n}", &a[..i])).collect::<Vec<_>>())
        });
        out.extend(range.unwrap_or_else(|| vec![p.to_string()]));
    }
    out
}

/// The netlist of a schematic that was followed.
pub fn build(w: &Wired) -> (Netlist, Findings) {
    let (mut list, mut found) = (Netlist::default(), Findings::default());
    let names = w.names();
    let mut parts: BTreeMap<(String, u64, String), Part> = BTreeMap::new();
    let mut units: BTreeMap<&str, BTreeSet<i64>> = BTreeMap::new();
    let mut spots: BTreeMap<usize, BTreeSet<(&str, usize, quarter_board::At)>> = BTreeMap::new();
    let mut on: BTreeMap<(&str, String), usize> = BTreeMap::new();
    let mut nets: BTreeMap<usize, Vec<Pin>> = BTreeMap::new();
    let (mut twice, mut torn, mut forms) = (vec![], vec![], vec![]);
    let crossed: BTreeSet<usize> = w.crosses.iter().map(|c| c.2).collect();
    for u in w.units.iter().filter(|u| !u.name.starts_with('#')) {
        if u.off_board {
            found.aside.push(u.name.clone());
            continue;
        }
        if u.name.is_empty() || u.name.ends_with('?') {
            found.unnumbered.push(format!("{} ({})", if u.name.is_empty() { "a part" } else { &u.name }, u.value));
            continue;
        }
        let footprint = u.field("Footprint").trim().to_string();
        let value = if u.value.trim().is_empty() { "~".to_string() } else { u.value.clone() };
        let again = !units.entry(&u.name).or_default().insert(u.unit);
        match parts.get_mut(&order(&u.name)) {
            // The other pieces of one chip have the same symbol and the same value. Anything else is another part.
            Some(p) if !again && u.several && p.symbol == u.kind && p.value == value => {
                // As KiCad does it: the numbers of the pieces on the sheet of the first one.
                if w.paths.get(u.sheet) == Some(&p.path) {
                    p.ids.push(u.id.clone());
                }
                p.dnp |= u.dnp;
                if p.footprint.is_empty() {
                    p.footprint = footprint;
                } else if !footprint.is_empty() && footprint != p.footprint {
                    forms.push(format!("{} ({} and {footprint})", u.name, p.footprint));
                }
            }
            Some(p) => twice.push(format!("{} ({} and {})", u.name, p.value, value)),
            None => {
                let own = |k: &str| !matches!(k, "Reference" | "Value" | "Footprint") && !k.starts_with("ki_");
                let fields = u.fields.iter().filter(|(k, v)| own(k) && !k.is_empty() && !matches!(v.trim(), "" | "~")).cloned().collect();
                let sheet = w.sheets.get(u.sheet).cloned().unwrap_or_default();
                let path = w.paths.get(u.sheet).cloned().unwrap_or_default();
                parts.insert(order(&u.name), Part { name: u.name.clone(), value, footprint, symbol: u.kind.clone(), sheet, path, ids: vec![u.id.clone()], dnp: u.dnp, fields });
            }
        }
        for p in &u.pins {
            spots.entry(p.net).or_default().insert((u.id.as_str(), u.sheet, p.at));
            for number in numbers(&p.number) {
                match on.insert((u.name.as_str(), number.clone()), p.net) {
                    // Pins of one number that lie on one net are one pad.
                    Some(n) if n == p.net => continue,
                    Some(_) => torn.push(format!("{} pin {number}", u.name)),
                    None => {}
                }
                let mark = if crossed.contains(&p.net) && !p.kind.contains("no_connect") { "+no_connect" } else { "" };
                let function = if p.name == "~" { String::new() } else { p.name.clone() };
                nets.entry(p.net).or_default().push(Pin { part: u.name.clone(), pin: number, function, kind: format!("{}{mark}", p.kind) });
            }
        }
    }
    for (n, mut pins) in nets {
        pins.sort_by_key(|p| (order(&p.part), order(&p.pin)));
        if spots[&n].len() == 1 {
            let mut who = format!("{} pin {}", pins[0].part, pins.iter().map(|p| p.pin.as_str()).collect::<Vec<_>>().join(" and "));
            if !w.nets[n].name.is_empty() {
                _ = write!(who, " (alone on {})", w.nets[n].name);
            }
            if pins.iter().all(|p| p.kind.contains("no_connect")) { found.marked.push(who) } else { found.open.push(who) }
        }
        let name = names[n].clone();
        if list.nets.contains_key(&name) {
            found.one_name.push(name.clone());
        }
        list.nets.entry(name).or_default().extend(pins);
    }
    list.parts = parts.into_values().collect();
    let named = |f: &dyn Fn(&Part) -> bool| list.parts.iter().filter(|p| f(p)).map(|p| p.name.clone()).collect::<Vec<_>>();
    found.no_footprint = named(&|p| p.footprint.is_empty());
    found.no_value = named(&|p| p.value == "~");
    found.dnp = named(&|p| p.dnp);
    found.variables = named(&|p| [&p.value, &p.footprint].iter().any(|v| v.contains("${")));
    (found.twice, found.torn, found.forms) = (sorted(twice), sorted(torn), sorted(forms));
    for l in [&mut found.aside, &mut found.unnumbered, &mut found.one_name, &mut found.open, &mut found.marked] {
        *l = sorted(std::mem::take(l));
    }
    found.buses = w.bus_names;
    (list, found)
}

/// A schematic file, or a project by its folder or its .kicad_pro, with every sheet below it.
pub fn load(path: &Path) -> Result<Loaded, String> {
    if path.is_dir() {
        let projects = std::fs::read_dir(path).into_iter().flatten().flatten().filter(|f| f.path().extension().is_some_and(|e| e.eq_ignore_ascii_case("kicad_pro"))).count();
        if projects > 1 {
            return Err(format!("{} holds {projects} KiCad projects. Name the .kicad_sch of the one you mean", path.display()));
        }
    }
    if !path.exists() {
        return Err(format!("{} was not opened: there is no such file", path.display()));
    }
    let root = find(path)?.sch.ok_or_else(|| format!("{} has no schematic (.kicad_sch) beside it", path.display()))?;
    let all = sheets(&root)?;
    let mut lost = vec![];
    let mut files = vec![];
    for (p, _, bytes) in all {
        let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let doc = quarter_board::Doc::read(&bytes).map_err(|e| format!("{name}: {e}"))?;
        let root = doc.root();
        let has: BTreeSet<&str> = root.one("lib_symbols").map(|l| l.all("symbol").map(|s| s.at(1)).collect()).unwrap_or_default();
        for s in root.all("symbol").filter(|s| !s.one("lib_name").or_else(|| s.one("lib_id")).is_some_and(|l| has.contains(l.at(1)))) {
            lost.push(format!("{} of {name}", s.field(&["Reference"])));
        }
        files.push((name, bytes));
    }
    let dir = root.parent().map(Path::to_path_buf).unwrap_or_default();
    let w = crate::wired::read(&String::from_utf8_lossy(&files[0].1), &crate::work::beside(&dir))?;
    let (list, mut found) = build(&w);
    found.lost = sorted(lost);
    Ok(Loaded { name: files[0].0.clone(), path: root, list, found, files })
}

impl Netlist {
    pub fn pins(&self) -> usize {
        self.nets.values().map(Vec::len).sum()
    }

    pub fn part(&self, name: &str) -> Option<&Part> {
        self.parts.iter().find(|p| p.name == name)
    }

    /// The file, in the words that KiCad's own netlists have.
    pub fn text(&self, source: &str) -> String {
        let q = quoted;
        let mut o = format!("(export (version \"E\")\n  (design\n    (source {})\n    (date {})\n    (tool {}))\n  (components\n", q(source), q(&quarter_report::today()), q(&format!("Voltage {}", env!("CARGO_PKG_VERSION"))));
        for p in &self.parts {
            _ = write!(o, "    (comp (ref {})\n      (value {})\n", q(&p.name), q(&p.value));
            if !p.footprint.is_empty() {
                _ = writeln!(o, "      (footprint {})", q(&p.footprint));
            }
            if !p.fields.is_empty() {
                o += "      (fields\n";
                p.fields.iter().for_each(|(k, v)| _ = writeln!(o, "        (field (name {}) {})", q(k), q(v)));
                o += "      )\n";
            }
            let (lib, part) = p.symbol.split_once(':').unwrap_or(("", &p.symbol));
            _ = writeln!(o, "      (libsource (lib {}) (part {}) (description \"\"))", q(lib), q(part));
            if p.dnp {
                o += "      (property (name \"dnp\"))\n";
            }
            _ = writeln!(o, "      (sheetpath (names {}) (tstamps {}))\n      (tstamps {}))", q(&p.sheet), q(&p.path), p.ids.iter().map(|i| q(i)).collect::<Vec<_>>().join(" "));
        }
        o += "  )\n  (nets\n";
        for (code, (name, pins)) in self.nets.iter().enumerate() {
            _ = write!(o, "    (net (code \"{}\") (name {})", code + 1, q(name));
            for p in pins {
                _ = write!(o, "\n      (node (ref {}) (pin {})", q(&p.part), q(&p.pin));
                if !p.function.is_empty() {
                    _ = write!(o, " (pinfunction {})", q(&p.function));
                }
                _ = write!(o, " (pintype {}))", q(&p.kind));
            }
            o += ")\n";
        }
        o + "  )\n)\n"
    }

    /// Reads a netlist file, ours or KiCad's own.
    pub fn read(text: &str) -> Result<Netlist, String> {
        let root = parse(text)?;
        if root.name() != "export" {
            return Err("it is not a KiCad netlist".into());
        }
        let say = |n: &Node, what: &str| n.one(what).map_or(String::new(), |x| x.at(1).to_string());
        let mut list = Netlist::default();
        for c in root.one("components").ok_or("it has no list of components")?.all("comp") {
            let source = c.one("libsource");
            let of = |what: &str| source.map_or(String::new(), |s| say(s, what));
            let sheet = c.one("sheetpath");
            let field = |f: &Node| (say(f, "name"), f.items().iter().skip(1).find(|x| x.is_text()).map_or(String::new(), |x| x.text().to_string()));
            list.parts.push(Part {
                name: say(c, "ref"),
                value: say(c, "value"),
                footprint: say(c, "footprint"),
                symbol: format!("{}:{}", of("lib"), of("part")).trim_start_matches(':').into(),
                sheet: sheet.map_or(String::new(), |s| say(s, "names")),
                path: sheet.map_or(String::new(), |s| say(s, "tstamps")),
                ids: c.one("tstamps").map_or(vec![], |t| t.items().iter().skip(1).map(|i| i.text().to_string()).collect()),
                dnp: c.all("property").any(|p| say(p, "name") == "dnp"),
                fields: c.one("fields").map_or(BTreeMap::new(), |f| f.all("field").map(field).collect()),
            });
        }
        for n in root.one("nets").ok_or("it has no list of nets")?.all("net") {
            let pins = n.all("node").map(|p| Pin { part: say(p, "ref"), pin: say(p, "pin"), function: say(p, "pinfunction"), kind: say(p, "pintype") }).collect();
            if list.nets.insert(say(n, "name"), pins).is_some() {
                return Err(format!("it has two nets called {}", say(n, "name")));
            }
        }
        Ok(list)
    }
}

fn many(n: usize, what: &str) -> String {
    if n == 1 { format!("1 {what}") } else { format!("{n} {what}s") }
}

pub fn cli(args: impl Iterator<Item = String>) -> i32 {
    crate::cmd::code(run(args))
}

fn run(mut args: impl Iterator<Item = String>) -> Result<i32, String> {
    let file = args.next().filter(|a| !a.starts_with("--")).ok_or(USAGE)?;
    let (mut to, mut force, mut json) = (None, false, false);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--to" => to = Some(PathBuf::from(crate::cmd::next(&a, &mut args)?)),
            "--force" => force = true,
            "--json" => json = true,
            _ => return Err(USAGE.into()),
        }
    }
    if let Some(t) = to.as_ref().filter(|t| !t.extension().is_some_and(|e| e.eq_ignore_ascii_case("net"))) {
        return Err(format!("{} does not end with .net, as a KiCad netlist does", t.display()));
    }
    let l = load(Path::new(&file))?;
    let (list, found) = (&l.list, &l.found);
    let (wrong, unfollowed, missing) = (found.wrong(), found.unfollowed(), found.missing());
    let mut out = format!("{}: {}, {}, {}.\n", l.name, many(list.parts.len(), "component"), many(list.nets.len(), "net"), many(list.pins(), "pin"));
    for (what, who) in wrong.iter().chain(&missing) {
        _ = writeln!(out, "[FAIL]        {what}: {}.", who.join(", "));
    }
    unfollowed.iter().for_each(|u| _ = writeln!(out, "[not checked] {u}."));
    if !found.variables.is_empty() {
        _ = writeln!(out, "[not checked] A text variable such as ${{NAME}} is not filled in: {}. The netlist has it as it was typed.", found.variables.join(", "));
    }
    for (what, who) in [("Marked as joined to nothing", &found.marked), ("Not on the board, so not in the netlist", &found.aside), ("Do not fit (DNP), in the netlist", &found.dnp)] {
        if !who.is_empty() {
            _ = writeln!(out, "{what}: {}.", who.join(", "));
        }
    }
    if list.parts.is_empty() {
        _ = writeln!(out, "[not checked] The schematic has no component on the board, so there is no netlist.");
    }
    let mut written = None;
    let refused = !wrong.is_empty() || !unfollowed.is_empty() || list.parts.is_empty();
    if let Some(to) = to {
        if refused {
            _ = writeln!(out, "Nothing was written: the netlist would be wrong.");
        } else {
            let text = list.text(&l.name);
            if Netlist::read(&text).as_ref() != Ok(list) {
                return Err("The netlist could not be read back as it was, so nothing was written. A name in the schematic holds a sign that a netlist cannot hold".into());
            }
            let mut open = std::fs::OpenOptions::new();
            if force { open.write(true).create(true).truncate(true) } else { open.write(true).create_new(true) };
            open.open(&to).and_then(|mut f| std::io::Write::write_all(&mut f, text.as_bytes())).map_err(|e| {
                let why = if e.kind() == std::io::ErrorKind::AlreadyExists { "it is there already. Use --force to replace it, or name another file".to_string() } else { e.to_string() };
                format!("{} was not written: {why}", to.display())
            })?;
            let back = quarter_report::read_text(&to, crate::csv::LARGEST_CAPTURE).map_err(|e| e.to_string()).and_then(|t| Netlist::read(&t));
            if back.as_ref() != Ok(list) {
                return Err(format!("{} was written, but it does not read back as the schematic. Do not use it", to.display()));
            }
            _ = writeln!(out, "Written: {}\nRead back from the file: {} with value and footprint, {} and {}, all as in the schematic.\nIn KiCad's PCB editor: File, Import, Netlist.", to.display(), many(list.parts.len(), "component"), many(list.nets.len(), "net"), many(list.pins(), "pin"));
            written = Some(to.display().to_string());
        }
    }
    let code = if !wrong.is_empty() || !missing.is_empty() { 3 } else if refused || !found.variables.is_empty() { 5 } else { 0 };
    if json {
        let lists = |l: &[(&str, &[String])]| l.iter().map(|(w, who)| json!({"what": w, "names": who})).collect::<Vec<_>>();
        println!("{:#}", json!({"schematic": l.name, "components": list.parts.len(), "nets": list.nets.len(), "pins": list.pins(), "wrong": lists(&wrong), "missing": lists(&missing), "not_followed": unfollowed, "variables": found.variables, "marked_not_connected": found.marked, "not_on_the_board": found.aside, "dnp": found.dnp, "written": written, "exit_code": code}));
    } else {
        print!("{out}");
    }
    Ok(code)
}
