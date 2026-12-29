//! `voltage block SCHEMATIC BLOCK --at X,Y --to NEW` (row 43): a circuit that was saved as a schematic of its own is put into another one.
//!
//! The block gets new references and new ids. A local label that the schematic has too gets a new name, so that two copies of one
//! block stay apart; power symbols, global labels and the names after --join are what connects it. The result is read back before it
//! is written: every net of the block and of the schematic is as it was, and what the two have in common has one name in both.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::path::Path;

use quarter_board::look::{things, Kind};
use quarter_board::node::{mm, parse, quoted, tidy, Node};

use crate::wired::Wired;

pub const USAGE: &str = "usage: voltage block SCHEMATIC.kicad_sch BLOCK.kicad_sch --at X,Y --to NEW.kicad_sch [--join NAME,NAME] [--force]\n         puts a saved circuit (a schematic of one sheet) into a schematic of the same KiCad version. --at is where the upper left corner of the block goes, in mm, on the grid of 1.27 mm. Its components get new references. Its power symbols and global labels connect to those of the schematic; its local labels do so only when --join names them, and get a new name otherwise; exit codes: 0 written and read back, 2 not done, and no file was written";

const GRID: i64 = 12_700;

pub(crate) type Cuts = Vec<(Range<usize>, String)>;

/// Puts new words at places of a text. The places do not overlap.
pub(crate) fn cut(text: &str, mut cuts: Cuts) -> String {
    cuts.sort_by_key(|c| c.0.start);
    let (mut out, mut from) = (String::new(), 0);
    for (r, new) in cuts {
        out += &text[from..r.start];
        out += &new;
        from = r.end;
    }
    out + &text[from..]
}

/// Which net each pin is on, "U1.3" by "U1.3".
pub(crate) fn pins(w: &Wired) -> BTreeMap<(String, String), usize> {
    w.units.iter().flat_map(|u| u.pins.iter().map(|p| ((u.name.clone(), p.number.clone()), p.net))).collect()
}

/// The pins that are joined with each other, one set for each net.
pub(crate) fn groups(all: &BTreeMap<(String, String), usize>, of: &dyn Fn(&str) -> Option<String>) -> BTreeSet<BTreeSet<(String, String)>> {
    let mut nets: BTreeMap<usize, BTreeSet<(String, String)>> = BTreeMap::new();
    for ((part, pin), net) in all {
        if let Some(name) = of(part) {
            nets.entry(*net).or_default().insert((name, pin.clone()));
        }
    }
    nets.into_values().collect()
}

/// The names that a net has by labels, power symbols and hidden power pins.
fn names(w: &Wired) -> Vec<BTreeSet<String>> {
    let mut out = vec![BTreeSet::new(); w.nets.len()];
    for l in &w.labels {
        out[l.net].insert(l.name.clone());
    }
    for s in &w.signs {
        s.pins.iter().filter(|p| p.feeds).for_each(|p| _ = out[p.net].insert(s.value.clone()));
    }
    for p in w.units.iter().flat_map(|u| &u.pins).filter(|p| p.hidden && p.feeds) {
        out[p.net].insert(p.name.clone());
    }
    out
}

/// "R" and 12 of "R12"; None without a number.
fn split(name: &str) -> Option<(&str, u32)> {
    let cut = name.trim_end_matches(|c: char| c.is_ascii_digit()).len();
    Some((&name[..cut], name[cut..].parse().ok()?))
}

/// A reference for each part: its own when nobody has it, or else the next free number.
pub(crate) fn renamed(of: &BTreeSet<String>, taken: &BTreeSet<String>) -> Result<BTreeMap<String, String>, String> {
    let mut used: BTreeSet<String> = taken.clone();
    let mut out = BTreeMap::new();
    for name in of.iter().filter(|n| !taken.contains(*n)) {
        used.insert(name.clone());
        out.insert(name.clone(), name.clone());
    }
    for name in of.iter().filter(|n| taken.contains(*n)) {
        let (letters, from) = split(name).ok_or_else(|| format!("{name} has no number. Run voltage annotate on it first"))?;
        let new = (from + 1..100_000).map(|n| format!("{letters}{n}")).find(|n| !used.contains(n)).ok_or("there is no free reference")?;
        used.insert(new.clone());
        out.insert(name.clone(), new);
    }
    Ok(out)
}

/// Moves everything in a list by so much: places, corners and the points of wires.
fn shift(n: &Node, by: (i64, i64), cuts: &mut Cuts) {
    for i in n.items() {
        if matches!(i.name(), "at" | "xy" | "start" | "mid" | "end" | "center") && i.items().len() > 2 {
            cuts.push((i.items()[1].place(), mm(i.step(1) + by.0)));
            cuts.push((i.items()[2].place(), mm(i.step(2) + by.1)));
        } else {
            shift(i, by, cuts);
        }
    }
}

/// A new id for everything in a list that has one.
pub(crate) fn fresh(n: &Node, cuts: &mut Cuts) {
    for i in n.items() {
        if i.name() == "uuid" && i.items().len() > 1 {
            cuts.push((i.items()[1].place(), quoted(&quarter_board::doc::uuid())));
        } else {
            fresh(i, cuts);
        }
    }
}

/// One space where there is more, to hold two definitions of a symbol against each other.
fn plain(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ").replace("( ", "(").replace(" )", ")")
}

fn version(root: &Node) -> String {
    root.one("version").map_or(String::new(), |v| v.at(1).to_string())
}

/// The file of a schematic that stands alone, and what is joined in it.
pub(crate) fn alone(path: &str) -> Result<(String, Wired), String> {
    let bytes = quarter_report::read_file(path, crate::csv::LARGEST_CAPTURE).map_err(|e| format!("{path} was not opened: {e}"))?;
    let doc = quarter_board::Doc::read(&bytes).map_err(|e| format!("{path}: {e}"))?;
    if let Some(why) = doc.locked() {
        return Err(format!("{path}: {why}"));
    }
    if !doc.alone() {
        return Err(format!("{path} is a sheet of a larger project"));
    }
    let dir = Path::new(path).parent().map(Path::to_path_buf).unwrap_or_default();
    let w = crate::wired::read(doc.text(), &crate::work::beside(&dir)).map_err(|e| format!("{path}: {e}"))?;
    if !w.lost.is_empty() {
        return Err(format!("{path} holds no symbol for {}", w.lost.join(", ")));
    }
    Ok((doc.text().to_string(), w))
}

pub fn cli(args: impl Iterator<Item = String>) -> i32 {
    crate::cmd::code(run(args))
}

fn run(mut args: impl Iterator<Item = String>) -> Result<i32, String> {
    let (mut files, mut at, mut to, mut join, mut force) = (vec![], None, None, BTreeSet::new(), false);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--at" => at = Some(crate::cmd::next(&a, &mut args)?),
            "--to" => to = Some(crate::cmd::next(&a, &mut args)?),
            "--join" => join.extend(crate::cmd::next(&a, &mut args)?.split(',').map(|n| n.trim().to_string())),
            "--force" => force = true,
            x if x.starts_with("--") => return Err(USAGE.into()),
            _ => files.push(a),
        }
    }
    let ([file, block_file], Some(at), Some(to)) = (files.as_slice(), at, to) else { return Err(USAGE.into()) };
    let at = place(&at)?;
    if !to.ends_with(".kicad_sch") {
        return Err(format!("{to} does not end with .kicad_sch"));
    }
    let (text, w) = alone(file)?;
    let (block, b) = alone(block_file)?;
    let (root, inside) = (parse(&text)?, parse(&block)?);
    if version(&root) != version(&inside) {
        return Err(format!("{file} has the file format {} and {block_file} {}. Open and save both in the same KiCad first", version(&root), version(&inside)));
    }
    let kinds = ["symbol", "wire", "label", "global_label", "junction", "no_connect", "text", "polyline", "bezier", "rectangle", "circle", "arc"];
    // What belongs to the file and not to the circuit. Everything else that is not copied is refused by its name: a rule area or a
    // table that stayed behind without a word would be lost.
    let head = ["version", "generator", "generator_version", "uuid", "paper", "page", "title_block", "lib_symbols", "sheet_instances", "symbol_instances", "embedded_fonts", "embedded_files", "bus_alias", "group"];
    if let Some(n) = inside.items().iter().find(|n| !n.items().is_empty() && !kinds.contains(&n.name()) && !head.contains(&n.name())) {
        return Err(format!("{block_file} has a {}, which a block may not have", n.name().replace('_', " ")));
    }
    let corner = things(&inside).iter().filter(|t| t.kind != Kind::Words).map(|t| t.room.0).reduce(|a, b| (a.0.min(b.0), a.1.min(b.1))).ok_or_else(|| format!("{block_file} is empty"))?;
    // By whole steps, so that its pins stay on the grid.
    let step = |v: i64| (v as f64 / GRID as f64).round() as i64 * GRID;
    let by = (step(at.0 - corner.0), step(at.1 - corner.1));

    let refs = |w: &Wired| w.units.iter().chain(&w.signs).map(|u| u.name.clone()).collect::<BTreeSet<String>>();
    if let Some(u) = b.units.iter().find(|u| u.name.ends_with('?')) {
        return Err(format!("{} of {block_file} has no number yet. Run voltage annotate on it first", u.name));
    }
    let new = renamed(&refs(&b), &refs(&w))?;
    // Local names that both have, and that nobody wants to join. A name that a power symbol of the block has too stays with it.
    let taken: BTreeSet<String> = names(&w).into_iter().flatten().collect();
    let wide: BTreeSet<&String> = b.signs.iter().map(|s| &s.value).chain(b.labels.iter().filter(|l| l.global).map(|l| &l.name)).collect();
    let own: BTreeSet<String> = b.labels.iter().filter(|l| !l.global && !wide.contains(&l.name)).map(|l| l.name.clone()).collect();
    if let Some(n) = join.iter().find(|n| !own.contains(*n) || !taken.contains(*n)) {
        return Err(format!("--join {n}: a local label of the block and a name in the schematic are needed, and one of the two is not there"));
    }
    let mut labels: BTreeMap<String, String> = BTreeMap::new();
    for n in own.iter().filter(|n| taken.contains(*n) && !join.contains(*n)) {
        let free = (2..100_000).map(|k| format!("{n}_{k}")).find(|x| !taken.contains(x) && !own.contains(x) && !labels.values().any(|l| l == x)).ok_or("there is no free name for a label")?;
        labels.insert(n.clone(), free);
    }

    // The project and the path that the parts of the schematic have.
    let own_path = format!("/{}", root.uuid());
    let (project, path) = root.all("symbol").filter_map(|s| s.one("instances")).flat_map(|i| i.all("project")).find_map(|p| Some((p.at(1).to_string(), p.one("path")?.at(1).to_string()))).unwrap_or((String::new(), own_path));
    let mut cuts: Cuts = vec![];
    for n in inside.items().iter().filter(|n| kinds.contains(&n.name())) {
        let here = n.one("instances").map(Node::place);
        let mut more: Cuts = vec![];
        shift(n, by, &mut more);
        fresh(n, &mut more);
        match n.name() {
            "symbol" => {
                let old = b.units.iter().chain(&b.signs).find(|u| u.id == n.uuid()).ok_or("a symbol of the block has no id")?;
                let name = &new[&old.name];
                let place = here.clone().ok_or_else(|| format!("{block_file} is of KiCad 6. Open and save it in KiCad 7 or later first"))?;
                more.push((place, format!("(instances (project {} (path {} (reference {}) (unit {}))))", quoted(&project), quoted(&path), quoted(name), old.unit)));
                if let Some(v) = n.property(&["Reference"]).and_then(|p| p.items().get(2)) {
                    more.push((v.place(), quoted(name)));
                }
            }
            "label" => {
                if let Some(l) = labels.get(n.at(1)) {
                    more.push((n.items()[1].place(), quoted(l)));
                }
            }
            _ => {}
        }
        // The old instances go as a whole, and nothing is changed inside of them.
        more.retain(|c| !here.as_ref().is_some_and(|h| c.0.start > h.start && c.0.end < h.end));
        cuts.extend(more);
    }
    let moved = cut(&block, cuts);
    let inside = parse(&moved)?;
    let items: Vec<String> = inside.items().iter().filter(|n| kinds.contains(&n.name())).map(|n| moved[n.place()].to_string()).collect();
    // The symbols that the schematic does not know yet.
    let lib = root.one("lib_symbols").ok_or_else(|| format!("{file} has no list of symbols"))?;
    let mut learn = vec![];
    for s in inside.one("lib_symbols").into_iter().flat_map(|l| l.all("symbol")) {
        match lib.all("symbol").find(|o| o.at(1) == s.at(1)) {
            Some(o) if plain(&text[o.place()]) != plain(&moved[s.place()]) => return Err(format!("the symbol {} is another one in {block_file} than in {file}. Update the symbols of both from the library in KiCad first", s.at(1))),
            Some(_) => {}
            None => learn.push(moved[s.place()].to_string()),
        }
    }
    let laid = |all: &[String], depth: usize| all.iter().map(|l| format!("\n{}", tidy(l, depth))).collect::<String>();
    let end = root.items().iter().find(|n| matches!(n.name(), "sheet_instances" | "symbol_instances" | "embedded_fonts")).map_or(root.place().end - 1, |n| n.place().start);
    let lib_end = lib.place().end - 1;
    let done = cut(&text, vec![(lib_end..lib_end, laid(&learn, 2) + "\n\t"), (end..end, laid(&items, 1).trim_start().to_string() + "\n\t")]);

    // Read back, and held against both.
    let dir = Path::new(file).parent().map(Path::to_path_buf).unwrap_or_default();
    let now = crate::wired::read(&done, &crate::work::beside(&dir)).map_err(|e| format!("the schematic would not be read again, so nothing was written: {e}"))?;
    let (before, blocks, after) = (pins(&w), pins(&b), pins(&now));
    let ours: BTreeSet<&String> = new.values().collect();
    let theirs = refs(&w);
    let same = |n: &str| Some(n.to_string());
    if groups(&after, &|n| theirs.contains(n).then(|| n.to_string())) != groups(&before, &same) || groups(&after, &|n| ours.contains(&n.to_string()).then(|| n.to_string())) != groups(&blocks, &|n| new.get(n).cloned()) {
        return Err("at this place the block would change a net of the schematic or of itself, so nothing was written. Choose another place with --at".into());
    }
    let (names_w, names_b) = (names(&w), names(&b));
    let mut joined: BTreeSet<String> = BTreeSet::new();
    for ((part, pin), net) in &blocks {
        let here = after[&(new[part].clone(), pin.clone())];
        let called: BTreeSet<String> = names_b[*net].iter().map(|n| if own.contains(n) { labels.get(n).unwrap_or(n).clone() } else { n.clone() }).collect();
        for (p, _) in after.iter().filter(|(p, n)| **n == here && theirs.contains(&p.0)) {
            let common = names_w[before[p]].intersection(&called).next();
            joined.insert(common.ok_or_else(|| format!("at this place the block would touch {}.{}, so nothing was written. Choose another place with --at", p.0, p.1))?.clone());
        }
    }
    let after_root = parse(&done)?;
    let all = things(&after_root);
    let ids: BTreeSet<&str> = inside.items().iter().map(|n| n.uuid()).filter(|u| !u.is_empty()).collect();
    let solid = |own: bool| all.iter().filter(move |t| t.kind == Kind::Part).filter(|t| ids.contains(t.id.as_str()) == own).collect::<Vec<_>>();
    for a in solid(true) {
        if let Some(o) = solid(false).into_iter().find(|o| a.room.0 .0 < o.room.1 .0 && o.room.0 .0 < a.room.1 .0 && a.room.0 .1 < o.room.1 .1 && o.room.0 .1 < a.room.1 .1) {
            return Err(format!("{} would lie over {}, so nothing was written. Choose another place with --at", a.name, o.name));
        }
    }
    let mut open = std::fs::OpenOptions::new();
    if force { open.write(true).create(true).truncate(true) } else { open.write(true).create_new(true) };
    open.open(&to).and_then(|mut o| std::io::Write::write_all(&mut o, done.as_bytes())).map_err(|e| format!("{to} was not written: {e}. A file that is there is replaced with --force only"))?;
    println!("Written: {to}, read back. The nets of {file} and of the block are as they were.");
    let parts: Vec<String> = new.iter().filter(|n| !n.0.starts_with('#')).map(|(a, b)| if a == b { a.clone() } else { format!("{a} is now {b}") }).collect();
    println!("Components: {}.", parts.join(", "));
    labels.iter().for_each(|(a, b)| println!("Label {a} of the block is now {b}, since the schematic has a {a}. --join {a} connects them instead."));
    println!("{}", if joined.is_empty() { "The block is connected to nothing yet.".to_string() } else { format!("Connected by name: {}.", joined.into_iter().collect::<Vec<_>>().join(", ")) });
    Ok(0)
}

pub(crate) fn place(s: &str) -> Result<(i64, i64), String> {
    let one = |v: &str| v.trim().parse::<f64>().ok().filter(|v| v.is_finite() && v.abs() < 1e4).map(|v| (v * 1e4).round() as i64);
    s.split_once(',').and_then(|(x, y)| Some((one(x)?, one(y)?))).ok_or_else(|| format!("{s} is not a place. Write x,y in mm, such as 101.6,50.8"))
}
