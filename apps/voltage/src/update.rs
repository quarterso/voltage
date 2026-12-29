//! `voltage update SCHEMATIC BOARD --to NEW.kicad_pcb` (row 41): the board gets what changed in the schematic, and with `--back` the
//! schematic the references and values that were changed on the board.
//!
//! A footprint belongs to the symbol whose number it carries, as in KiCad, and only without one to the symbol of its reference. When all
//! pads of a net go to one other net, its tracks, vias and zones go along. The new board is read back and held against the
//! netlist of the schematic, pad by pad, before it is written.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use quarter_board::node::{parse, quoted, tidy, Node};

use crate::arrange::{short, turned};
use crate::block::{cut, fresh, Cuts};
use crate::footprints::{Library, No};
use crate::netlist::{Loaded, Part};
use crate::pcb::Pcb;

pub const USAGE: &str = "usage: voltage update SCHEMATIC.kicad_sch|PROJECT BOARD.kicad_pcb --to NEW.kicad_pcb [--library FOLDER] [--remove] [--force]\n       voltage update SCHEMATIC.kicad_sch|PROJECT BOARD.kicad_pcb --back\n         brings a board up to its schematic: nets, references, values and footprints, and new components, which are placed to the right of the board. Footprints come from the project's libraries, the KiCad on this computer, or FOLDER. --remove takes away components that are no longer in the schematic; without it they are listed. --back takes references and values that were changed on the board into the schematic; its files are kept as FILE.before; exit codes: 0 both are the same now, 2 not done, and no file was changed, 5 written, and something is left for you";

/// The library name of a footprint, its reference and its value as they stand on the board, with their places in the file.
struct Label {
    text: String,
    place: std::ops::Range<usize>,
}

fn label(f: &Node, name: &str) -> Option<Label> {
    let old = name.to_lowercase();
    let n = f.all("property").find(|p| p.at(1) == name).or_else(|| f.all("fp_text").find(|t| t.at(1) == old))?;
    n.items().get(2).map(|i| Label { text: i.text().into(), place: i.place() })
}

/// The net of a pad as the board file writes it. Files of KiCad 9 and before have a number for each net.
struct Nets {
    numbers: Option<BTreeMap<String, usize>>,
    new: Vec<(usize, String)>,
}

impl Nets {
    fn of(root: &Node) -> Result<Nets, String> {
        if root.one("net").is_none() {
            return Ok(Nets { numbers: None, new: vec![] });
        }
        let mut all = BTreeMap::new();
        for n in root.all("net") {
            all.insert(n.at(2).to_string(), n.at(1).parse::<usize>().map_err(|_| format!("a net of the board has the number {}", n.at(1)))?);
        }
        Ok(Nets { numbers: Some(all), new: vec![] })
    }

    fn number(&mut self, name: &str) -> Option<usize> {
        let all = self.numbers.as_mut()?;
        if let Some(n) = all.get(name) {
            return Some(*n);
        }
        let n = all.values().max().map_or(1, |m| m + 1);
        all.insert(name.into(), n);
        self.new.push((n, name.into()));
        Some(n)
    }

    fn list(&mut self, name: &str) -> String {
        match self.number(name) {
            Some(n) => format!("(net {n} {})", quoted(name)),
            None => format!("(net {})", quoted(name)),
        }
    }
}

/// The name of the net of a pad, a zone or a track as it stands in the file.
fn net_name(n: &Node, numbers: &BTreeMap<String, String>) -> String {
    let Some(net) = n.one("net") else { return String::new() };
    if net.items().len() > 2 { net.at(2).to_string() } else { numbers.get(net.at(1)).cloned().unwrap_or_else(|| net.at(1).to_string()) }
}

pub fn cli(args: impl Iterator<Item = String>) -> i32 {
    crate::cmd::code(run(args))
}

fn run(mut args: impl Iterator<Item = String>) -> Result<i32, String> {
    let (mut files, mut to, mut folder, mut remove, mut back, mut force) = (vec![], None, None, false, false, false);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--to" => to = Some(crate::cmd::next(&a, &mut args)?),
            "--library" => folder = Some(PathBuf::from(crate::cmd::next(&a, &mut args)?)),
            "--remove" => remove = true,
            "--back" => back = true,
            "--force" => force = true,
            x if x.starts_with("--") => return Err(USAGE.into()),
            _ => files.push(a),
        }
    }
    let [sch, pcb] = files.as_slice() else { return Err(USAGE.into()) };
    if back != to.is_none() || back && (remove || force || folder.is_some()) || to.as_ref().is_some_and(|t| !t.ends_with(".kicad_pcb")) {
        return Err(USAGE.into());
    }
    if folder.as_ref().is_some_and(|f| !f.is_dir()) {
        return Err("--library is a folder that holds NAME.pretty folders".into());
    }
    let l = crate::netlist::load(sch.as_ref())?;
    if let Some((why, who)) = l.found.wrong().first() {
        return Err(format!("{why}: {}. Correct the schematic first", who.join(", ")));
    }
    if let Some(why) = l.found.unfollowed().first() {
        return Err(why.clone());
    }
    let board = crate::pcb::load(pcb.as_ref())?;
    let twice = board.twice();
    if !twice.is_empty() {
        return Err(format!("more than one component of the board has the reference {}", twice.join(", ")));
    }
    let text = String::from_utf8(board.bytes.clone()).map_err(|_| format!("{pcb} is not UTF-8 text"))?;
    let Some(to) = to else { return to_schematic(&l, &text) };
    let mut lib = Library::here(l.path.parent());
    if folder.is_some() {
        lib.folder = folder;
    }
    let (new, said, left) = forward(&l, &board, &text, &lib, remove)?;
    hold(&l, &new, &left)?;
    let mut open = std::fs::OpenOptions::new();
    if force { open.write(true).create(true).truncate(true) } else { open.write(true).create_new(true) };
    open.open(&to).and_then(|mut o| std::io::Write::write_all(&mut o, new.as_bytes())).map_err(|e| format!("{to} was not written: {e}. A file that is there is replaced with --force only"))?;
    println!("Written: {to}, read back against the netlist of {}.", l.name);
    if said.is_empty() {
        println!("Nothing had changed.");
    }
    said.iter().for_each(|s| println!("{s}."));
    left.iter().for_each(|s| println!("[not checked] {}.", s.1));
    Ok(if left.is_empty() { 0 } else { 5 })
}

/// Which part of the schematic each footprint of the board belongs to.
fn matched<'l>(l: &'l Loaded, feet: &[&Node]) -> Vec<Option<&'l Part>> {
    let by_path: BTreeMap<String, &Part> = l.list.parts.iter().flat_map(|p| p.ids.iter().map(move |i| (format!("{}{i}", p.path), p))).collect();
    let mut out: Vec<Option<&Part>> = feet.iter().map(|f| f.one("path").and_then(|p| by_path.get(p.at(1)).copied())).collect();
    let mut taken: BTreeSet<&str> = out.iter().flatten().map(|p| p.name.as_str()).collect();
    for (f, m) in feet.iter().zip(&mut out).filter(|x| x.1.is_none()) {
        let name = label(f, "Reference").map_or(String::new(), |t| t.text);
        // Only one that says nothing of its symbol, or one of the same kind: another part may have got its old name.
        let found = l.list.part(&name).filter(|p| !taken.contains(p.name.as_str()) && (f.one("path").is_none() || f.at(1) == p.footprint));
        if let Some(p) = found {
            taken.insert(p.name.as_str());
            *m = Some(p);
        }
    }
    out
}

/// What is left for a person: the part it is about, "" for none, and the words.
type Left = Vec<(String, String)>;

fn forward(l: &Loaded, board: &Pcb, text: &str, lib: &Library, remove: bool) -> Result<(String, Vec<String>, Left), String> {
    let root = parse(text)?;
    let mut nets = Nets::of(&root)?;
    let names: BTreeMap<String, String> = root.all("net").map(|n| (n.at(1).to_string(), n.at(2).to_string())).collect();
    let pins: BTreeMap<(&str, &str), &str> = l.list.nets.iter().flat_map(|(n, pins)| pins.iter().map(move |p| ((p.part.as_str(), p.pin.as_str()), n.as_str()))).collect();
    let feet: Vec<&Node> = root.items().iter().filter(|n| matches!(n.name(), "footprint" | "module")).collect();
    let owners = matched(l, &feet);
    let (mut cuts, mut said, mut left): (Cuts, Vec<String>, Left) = (vec![], vec![], vec![]);
    let mut fresh_feet: Vec<(&Part, (f64, f64), f64)> = vec![];
    // Where the pads of each old net go.
    let mut goes: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut changed: BTreeSet<String> = BTreeSet::new();
    for ((f, owner), foot) in feet.iter().zip(&owners).zip(&board.feet) {
        let name = if foot.reference.is_empty() { "a component without a reference".to_string() } else { foot.reference.clone() };
        let Some(part) = owner else {
            if f.one("path").is_none() || foot.has("board_only") {
                // It was never in a schematic, such as a mounting hole.
                foot.pads.iter().filter(|p| !p.net.is_empty()).for_each(|p| _ = goes.entry(p.net.clone()).or_default().insert(p.net.clone()));
            } else if remove {
                cuts.push((f.place(), String::new()));
                said.push(format!("{name} is not in the schematic and was removed"));
            } else {
                left.push((name.clone(), format!("{name} is on the board and not in the schematic. --remove takes it away")));
                foot.pads.iter().filter(|p| !p.net.is_empty()).for_each(|p| _ = goes.entry(p.net.clone()).or_default().insert(p.net.clone()));
            }
            continue;
        };
        let at_pin = |pad: &str| pins.get(&(part.name.as_str(), pad)).copied();
        for p in f.all("pad") {
            let old = net_name(p, &names);
            if !old.is_empty() {
                goes.entry(old).or_default().insert(at_pin(p.at(1)).unwrap_or("").to_string());
            }
        }
        if !part.footprint.is_empty() && f.at(1) != part.footprint {
            if foot.back {
                left.push((part.name.clone(), format!("{} needs the footprint {}, and is on the bottom, where only KiCad can exchange it", part.name, part.footprint)));
            } else {
                cuts.push((f.place(), String::new()));
                fresh_feet.push((*part, foot.at, foot.turn));
                said.push(format!("{}: footprint {} in the place of {}", part.name, part.footprint, f.at(1)));
                continue;
            }
        }
        for (what, new) in [("Reference", &part.name), ("Value", &part.value)] {
            match label(f, what) {
                // "~" stands for no value.
                Some(t) if t.text != *new && !(new == "~" && t.text.is_empty()) => {
                    said.push(format!("{name}: {} {} is now {new}", what.to_lowercase(), t.text));
                    cuts.push((t.place, quoted(new)));
                }
                Some(_) => {}
                None => left.push((part.name.clone(), format!("{name} has no {} on the board", what.to_lowercase()))),
            }
        }
        let path = format!("{}{}", part.path, part.ids.first().map_or("", String::as_str));
        match f.one("path") {
            None => {
                let end = f.place().end - 1;
                cuts.push((end..end, format!(" (path {})\n", quoted(&path))));
            }
            Some(p) if !part.ids.iter().any(|i| p.at(1) == format!("{}{i}", part.path)) => cuts.push((p.items().get(1).ok_or("a path is empty")?.place(), quoted(&path))),
            Some(_) => {}
        }
        for p in f.all("pad") {
            let (old, new) = (net_name(p, &names), at_pin(p.at(1)).unwrap_or(""));
            if old == new {
                continue;
            }
            changed.insert(format!("{} pad {}", part.name, p.at(1)));
            match (p.one("net"), new) {
                (Some(n), "") => cuts.push((n.place(), String::new())),
                (Some(n), new) => cuts.push((n.place(), nets.list(new))),
                (None, new) => {
                    let end = p.place().end - 1;
                    cuts.push((end..end, format!(" {}", nets.list(new))));
                }
            }
        }
    }
    if !changed.is_empty() {
        said.push(format!("New nets at {}", changed.into_iter().collect::<Vec<_>>().join(", ")));
    }

    // Components that the board does not have yet stand in a row beside it.
    let there: BTreeSet<&str> = owners.iter().flatten().map(|p| p.name.as_str()).collect();
    let (x, mut y) = board.bounds().map_or((20., 20.), |b| (b.1 .0 + 10., b.0 .1 + 5.));
    for p in l.list.parts.iter().filter(|p| !there.contains(p.name.as_str())) {
        if p.footprint.is_empty() {
            left.push((p.name.clone(), format!("{} has no footprint in the schematic, so it is not on the board", p.name)));
            continue;
        }
        fresh_feet.push((p, (x, y), 0.));
        said.push(format!("{} is new, at {x:.2}, {y:.2}", p.name));
        y += 15.;
    }
    let numbered = root.one("version").and_then(|v| v.at(1).parse::<u32>().ok()).unwrap_or(0) >= 20_231_212;
    let mut more = String::new();
    for (part, at, turn) in fresh_feet {
        let source = lib.text(&part.footprint).map_err(|e| match e {
            No::Wrong(why) | No::Unknown(why) => format!("{}: {}, so nothing was written", part.name, why.trim_end_matches('.')),
        })?;
        let made = from_library(&source, part, at, turn, numbered, &|pad| pins.get(&(part.name.as_str(), pad)).map(|n| n.to_string()), &mut nets)?;
        more += &format!("\n{}", tidy(&made, 1));
    }

    // Copper goes along with its net when all pads of it did.
    let renamed: BTreeMap<&str, &str> = goes.iter().filter(|(old, new)| new.len() == 1 && !new.contains(*old) && !new.contains("")).filter_map(|(old, new)| Some((old.as_str(), new.first()?.as_str()))).collect();
    let mut torn: BTreeSet<&str> = BTreeSet::new();
    let mut moved: BTreeSet<&str> = BTreeSet::new();
    let used: BTreeSet<String> = l.list.nets.keys().cloned().collect();
    for n in root.items().iter().filter(|n| matches!(n.name(), "segment" | "arc" | "via" | "zone")) {
        let Some(net) = n.one("net") else { continue };
        let old = if n.name() == "zone" && n.one("net_name").is_some() { n.one("net_name").map_or(String::new(), |x| x.at(1).to_string()) } else { net_name(n, &names) };
        let Some((old, new)) = goes.get_key_value(&old) else {
            if !old.is_empty() && !used.contains(&old) {
                left.push((String::new(), format!("copper of the net {old}, which no pad is on")));
            }
            continue;
        };
        if let Some(to) = renamed.get(old.as_str()) {
            moved.insert(old);
            if let Some(i) = net.items().get(1) {
                let word = match nets.number(to) { Some(k) => k.to_string(), None => quoted(to) };
                cuts.push((i.place(), word));
            }
            if let Some(i) = net.items().get(2) {
                cuts.push((i.place(), quoted(to)));
            }
            if let Some(i) = n.one("net_name").and_then(|x| x.items().get(1)) {
                cuts.push((i.place(), quoted(to)));
            }
        } else if new.iter().any(|x| x != old) {
            torn.insert(old);
        }
    }
    said.extend(moved.iter().map(|o| format!("Net {o} is now {}, with its tracks and zones", renamed[*o])));
    left.extend(torn.into_iter().map(|o| (String::new(), format!("the net {o} was divided. Look at its tracks and zones, and run voltage drc"))));
    let end = root.place().end - 1;
    if !nets.new.is_empty() {
        let after = root.all("net").last().ok_or("the board has no list of nets")?.place().end;
        cuts.push((after..after, nets.new.iter().map(|(n, name)| format!("\n\t(net {n} {})", quoted(name))).collect()));
    }
    if !more.is_empty() {
        cuts.push((end..end, more + "\n"));
    }
    left.sort();
    left.dedup();
    Ok((cut(text, cuts), said, left))
}

/// A footprint of a library as a board holds it.
fn from_library(source: &str, part: &Part, at: (f64, f64), turn: f64, numbered: bool, net: &dyn Fn(&str) -> Option<String>, nets: &mut Nets) -> Result<String, String> {
    let root = parse(source)?;
    let mut cuts: Cuts = vec![];
    fresh(&root, &mut cuts);
    let name = root.items().get(1).ok_or("a library footprint has no name")?;
    let id = quarter_board::doc::uuid();
    let id = if numbered { format!("(uuid {})", quoted(&id)) } else { format!("(tstamp {id})") };
    let path = format!("{}{}", part.path, part.ids.first().map_or("", String::as_str));
    // Its own id, when it has one, is the first thing in it.
    let own = root.one("uuid").or_else(|| root.one("tstamp"));
    cuts.retain(|c| !own.is_some_and(|o| c.0.start >= o.place().start && c.0.end <= o.place().end));
    for n in root.items().iter().filter(|n| matches!(n.name(), "version" | "generator" | "generator_version" | "uuid" | "tstamp" | "at" | "path" | "tedit")) {
        cuts.push((n.place(), String::new()));
    }
    cuts.push((name.place(), quoted(&part.footprint)));
    let layer = root.one("layer").ok_or("a library footprint has no layer")?.place().end;
    cuts.push((layer..layer, format!(" {id} (at {} {} {}) (path {})", short(at.0), short(at.1), short(turn), quoted(&path))));
    for (what, new) in [("Reference", &part.name), ("Value", &part.value)] {
        let t = label(&root, what).ok_or_else(|| format!("the library footprint {} has no {}", part.footprint, what.to_lowercase()))?;
        cuts.push((t.place, quoted(new)));
    }
    for n in root.items().iter().filter(|n| matches!(n.name(), "pad" | "fp_text" | "property" | "fp_text_box")) {
        if let Some(a) = n.one("at").filter(|_| turn != 0.) {
            turned(a, turn, &mut cuts)?;
        }
        if n.name() != "pad" {
            continue;
        }
        if let Some(name) = net(n.at(1)) {
            let end = n.place().end - 1;
            cuts.push((end..end, format!(" {}", nets.list(&name))));
        }
    }
    Ok(cut(source, cuts))
}

/// The new board against the netlist: every part that is not left to a person is there once, with its value and the net of each pin.
fn hold(l: &Loaded, new: &str, left: &Left) -> Result<(), String> {
    let now = crate::pcb::read(new).map_err(|e| format!("the board would not be read again, so nothing was written: {e}"))?;
    if !now.twice().is_empty() {
        return Err(format!("two components would have the reference {}, so nothing was written", now.twice().join(", ")));
    }
    let open: BTreeSet<&str> = left.iter().map(|x| x.0.as_str()).collect();
    let mut pins: BTreeMap<&str, BTreeMap<&str, &str>> = BTreeMap::new();
    for (net, all) in &l.list.nets {
        for p in all {
            // Where only one pin is, the board has no net to speak of.
            pins.entry(&p.part).or_default().insert(&p.pin, if net.starts_with("unconnected-(") { "" } else { net });
        }
    }
    for p in l.list.parts.iter().filter(|p| !open.contains(p.name.as_str())) {
        let foot = now.feet.iter().find(|f| f.reference == p.name).ok_or_else(|| format!("{} would not be on the board, so nothing was written", p.name))?;
        for (pin, net) in pins.get(p.name.as_str()).into_iter().flatten() {
            let pads: Vec<_> = foot.pads.iter().filter(|q| q.number == *pin).collect();
            if pads.is_empty() {
                return Err(format!("the footprint of {} has no pad for pin {pin}, so nothing was written", p.name));
            }
            if pads.iter().any(|q| q.net != *net) {
                return Err(format!("{} pad {pin} would not be on the net {net}, so nothing was written", p.name));
            }
        }
    }
    Ok(())
}

/// References and values of the board, into the files of the schematic.
fn to_schematic(l: &Loaded, text: &str) -> Result<i32, String> {
    let root = parse(text)?;
    let feet: Vec<&Node> = root.items().iter().filter(|n| matches!(n.name(), "footprint" | "module") && n.one("path").is_some()).collect();
    let by_path: BTreeMap<String, &Part> = l.list.parts.iter().flat_map(|p| p.ids.iter().map(move |i| (format!("{}{i}", p.path), p))).collect();
    let (mut names, mut values): (BTreeMap<&str, String>, BTreeMap<&str, String>) = (BTreeMap::new(), BTreeMap::new());
    for f in &feet {
        let Some(p) = f.one("path").and_then(|p| by_path.get(p.at(1))) else { continue };
        let of = |what: &str| label(f, what).map(|t| t.text).filter(|t| !t.is_empty());
        if let Some(n) = of("Reference").filter(|n| *n != p.name) {
            if !n.chars().next().is_some_and(char::is_alphabetic) || !n.ends_with(|c: char| c.is_ascii_digit()) {
                return Err(format!("{} is called {n} on the board, which is no reference", p.name));
            }
            names.insert(&p.name, n);
        }
        if let Some(v) = of("Value").filter(|v| *v != p.value) {
            values.insert(&p.name, v);
        }
    }
    if names.is_empty() && values.is_empty() {
        println!("The references and values of the board are those of the schematic. Nothing was written.");
        return Ok(0);
    }
    // After the change every part has a name of its own.
    let after: Vec<&str> = l.list.parts.iter().map(|p| names.get(p.name.as_str()).map_or(p.name.as_str(), String::as_str)).chain(l.found.aside.iter().map(String::as_str)).collect();
    if let Some(n) = after.iter().enumerate().find(|(i, n)| after[..*i].contains(n)) {
        return Err(format!("two components of the schematic would be called {}, so nothing was written", n.1));
    }
    let files = crate::board_check::sheets(&l.path)?;
    let mut new: Vec<(PathBuf, Vec<u8>, String)> = vec![];
    for (path, _, bytes) in &files {
        let old = String::from_utf8(bytes.clone()).map_err(|_| format!("{} is not UTF-8 text", path.display()))?;
        let sheet = parse(&old)?;
        let mut cuts: Cuts = vec![];
        for s in sheet.all("symbol") {
            let paths: Vec<&Node> = s.one("instances").into_iter().flat_map(|i| i.all("project")).flat_map(|p| p.all("path")).filter_map(|p| p.one("reference")).collect();
            let own = s.property(&["Reference"]).ok_or("a symbol has no reference")?;
            if paths.is_empty() && !own.at(2).starts_with('#') {
                return Err(format!("{} is of KiCad 6. Open and save the project in KiCad 7 or later first", path.display()));
            }
            // Each use of a sheet has a reference of its own.
            for r in paths.iter().copied() {
                if let (Some(n), Some(i)) = (names.get(r.at(1)), r.items().get(1)) {
                    cuts.push((i.place(), quoted(n)));
                }
            }
            if let (Some(n), Some(i)) = (names.get(own.at(2)), own.items().get(2)) {
                cuts.push((i.place(), quoted(n)));
            }
            let used: BTreeSet<&str> = paths.iter().map(|r| r.at(1)).collect();
            let wanted: Vec<&String> = used.iter().filter_map(|u| values.get(u)).collect();
            if let Some(v) = wanted.first() {
                // A value is one for all uses of the sheet.
                if wanted.len() != used.len() || wanted.iter().any(|w| w != v) {
                    return Err(format!("the sheet {} is used more than once, and {} have different values on the board", path.display(), used.into_iter().collect::<Vec<_>>().join(", ")));
                }
                if let Some(i) = s.property(&["Value"]).and_then(|p| p.items().get(2)) {
                    cuts.push((i.place(), quoted(v)));
                }
            }
        }
        if !cuts.is_empty() {
            new.push((path.clone(), bytes.clone(), cut(&old, cuts)));
        }
    }
    let write = |p: &Path, b: &[u8]| std::fs::write(p, b).map_err(|e| format!("{} was not written: {e}", p.display()));
    for (p, old, _) in &new {
        write(&PathBuf::from(format!("{}.before", p.display())), old)?;
    }
    let done = new.iter().try_for_each(|(p, _, t)| write(p, t.as_bytes())).and_then(|()| {
        // Read back from the files: the same nets, with the new names in them.
        let now = crate::netlist::load(&l.path)?;
        let called = |n: &str| names.get(n).cloned().unwrap_or_else(|| n.to_string());
        let pins = |l: &Loaded, f: &dyn Fn(&str) -> String| l.list.nets.values().map(|n| n.iter().map(|p| (f(&p.part), p.pin.clone())).collect::<BTreeSet<_>>()).collect::<BTreeSet<_>>();
        let right = pins(&now, &|n| n.to_string()) == pins(l, &called) && l.list.parts.iter().all(|p| now.list.part(&called(&p.name)).is_some_and(|q| q.value == *values.get(p.name.as_str()).unwrap_or(&p.value)));
        if right { Ok(()) } else { Err("the schematic was not read back as it was asked for".to_string()) }
    });
    if let Err(e) = done {
        for (p, old, _) in &new {
            write(p, old)?;
        }
        return Err(format!("{e}, so its files are as they were"));
    }
    names.iter().for_each(|(a, b)| println!("{a} is now {b}."));
    values.iter().for_each(|(a, b)| println!("{a}: the value is now {b}."));
    println!("Written and read back: {}. Each is kept as it was with .before behind its name.", new.iter().map(|n| n.0.display().to_string()).collect::<Vec<_>>().join(", "));
    Ok(0)
}
