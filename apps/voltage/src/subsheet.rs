//! `voltage sheet ROOT CHILD --name NAME --at X,Y --pins VIN:input,VOUT:output` (row 32): a schematic becomes a sheet of another one. The
//! root gets the box of the sheet with its pins, the child its hierarchical labels, and the parts of the child their place in the
//! project, so that KiCad and `voltage draw` find them there. Both files are read back before one is written, and the
//! files as they were are kept.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use quarter_board::look::things;
use quarter_board::node::{mm, parse, quoted, tidy, Node};
use quarter_board::parts::EIGHT;

use crate::block::{cut, groups, pins, place, renamed, Cuts};

pub const USAGE: &str = "usage: voltage sheet ROOT.kicad_sch CHILD.kicad_sch --name NAME --at X,Y --pins LABEL:TYPE[,LABEL:TYPE]...\n         makes CHILD, a schematic in the folder of ROOT or below it, a sheet of ROOT: a box at X,Y in mm with a pin for each label of --pins. TYPE is input, output, bidirectional, tri_state or passive. A local label of the child with that name becomes a hierarchical label, and what is connected to it there is connected to the pin. Components of the child whose reference the project has already get a new one. Connect the pins with voltage draw ROOT \"wire ...\", and go on drawing in the child as before. Both files of KiCad 8 or later; each is kept as FILE.before; exit codes: 0 written and read back, 2 not done, and no file was changed";

const TYPES: [&str; 5] = ["input", "output", "bidirectional", "tri_state", "passive"];
/// Between two pins, and from the last one to the end of the box.
const STEP: i64 = 25_400;

pub fn cli(args: impl Iterator<Item = String>) -> i32 {
    crate::cmd::code(run(args))
}

fn open(path: &str) -> Result<String, String> {
    let bytes = quarter_report::read_file(path, crate::csv::LARGEST_CAPTURE).map_err(|e| format!("{path} was not opened: {e}"))?;
    let doc = quarter_board::Doc::read(&bytes).map_err(|e| format!("{path}: {e}"))?;
    if let Some(why) = doc.locked() {
        return Err(format!("{path}: {why}"));
    }
    if doc.version() < EIGHT {
        return Err(format!("{path} is older than KiCad 8. Open and save it in KiCad 8 or later first"));
    }
    if Path::new(&format!("{path}.before")).is_dir() {
        return Err(format!("{path}.before is a folder"));
    }
    Ok(doc.text().to_string())
}

/// Writes a file as a whole or not at all, and keeps the one before.
fn put(path: &Path, old: &str, new: &str) -> Result<(), String> {
    let done = std::fs::write(format!("{}.before", path.display()), old).and_then(|()| quarter_link::whole(path, new));
    done.map_err(|e| format!("{} was not written: {e}", path.display()))
}

fn run(args: impl Iterator<Item = String>) -> Result<i32, String> {
    let (files, own, _) = crate::cmd::split(args, USAGE, &["--name", "--at", "--pins"])?;
    let [root_file, child_file] = files.as_slice() else { return Err(USAGE.into()) };
    let (name, at, wanted) = (own.get("--name").ok_or(USAGE)?, place(own.get("--at").ok_or(USAGE)?)?, own.get("--pins").ok_or(USAGE)?);
    if name.trim().is_empty() || name.contains(['/', '"', '\\']) || name.contains(char::is_control) {
        return Err(format!("\"{name}\" is no name of a sheet"));
    }
    if at.0 % 12_700 != 0 || at.1 % 12_700 != 0 {
        return Err("--at is not on the grid of 1.27 mm, and wires would miss the pins".into());
    }
    let mut ports: Vec<(String, String)> = vec![];
    for p in wanted.split(',') {
        let (label, kind) = p.trim().rsplit_once(':').ok_or_else(|| format!("--pins: \"{p}\" is not LABEL:TYPE"))?;
        if label.is_empty() || !TYPES.contains(&kind) || ports.iter().any(|q| q.0 == label) {
            return Err(format!("--pins: \"{p}\" has no label, is there twice, or its type is not one of {}", TYPES.join(", ")));
        }
        ports.push((label.into(), kind.into()));
    }
    let dir = Path::new(root_file).parent().map(Path::to_path_buf).unwrap_or_default();
    let child_name = Path::new(child_file).strip_prefix(&dir).ok().filter(|p| !p.components().any(|c| !matches!(c, std::path::Component::Normal(_)))).map(|p| p.to_string_lossy().replace('\\', "/")).ok_or_else(|| format!("{child_file} is not in the folder of {root_file}. Write both paths the same way"))?;
    let (root_text, child_text) = (open(root_file)?, open(child_file)?);
    if Path::new(root_file).canonicalize().ok() == Path::new(child_file).canonicalize().ok() {
        return Err("a schematic cannot be its own sheet".into());
    }
    let (root, child) = (parse(&root_text)?, parse(&child_text)?);
    if child.one("sheet").is_some() {
        return Err(format!("{child_file} has sheets of its own. Add them after it is in the project"));
    }
    if root.all("sheet").any(|s| s.field(&["Sheetname", "Sheet name"]) == *name) {
        return Err(format!("{root_file} has a sheet {name} already"));
    }
    let used = root.all("sheet").any(|s| s.field(&["Sheetfile", "Sheet file"]) == child_name);
    let files_beside = crate::work::beside(&dir);
    let before = crate::wired::read(&root_text, &files_beside).map_err(|e| format!("{root_file}: {e}"))?;
    let alone = crate::wired::read(&child_text, &|_| None).map_err(|e| format!("{child_file}: {e}"))?;
    if root.uuid().is_empty() {
        return Err(format!("{root_file} has no id"));
    }

    // The labels of the child, and the pins they get.
    let mut cuts: Cuts = vec![];
    let there: BTreeSet<String> = child.all("hierarchical_label").map(|l| l.at(1).to_string()).collect();
    if let Some(l) = there.iter().find(|l| !ports.iter().any(|p| p.0 == **l)) {
        return Err(format!("{child_file} has a hierarchical label {l}, and --pins does not name it"));
    }
    for (label, kind) in &ports {
        if there.contains(label) {
            if child.all("hierarchical_label").any(|l| l.at(1) == label && l.one("shape").map_or("", |s| s.at(1)) != kind) {
                return Err(format!("the hierarchical label {label} of {child_file} is not of the type {kind}"));
            }
            continue;
        }
        let l = child.all("label").find(|l| l.at(1) == label).ok_or_else(|| format!("{child_file} has no label {label}"))?;
        cuts.push((l.items()[0].place(), "hierarchical_label".into()));
        let end = l.items()[1].place().end;
        cuts.push((end..end, format!(" (shape {kind})")));
    }

    // The box: inputs and the like at the left, outputs at the right.
    let (right, left): (Vec<&(String, String)>, Vec<&(String, String)>) = ports.iter().partition(|p| p.1 == "output");
    let long = |v: &[&(String, String)]| v.iter().map(|p| p.0.chars().count()).max().unwrap_or(0) as i64;
    let wide = ((long(&left) + long(&right)) * 13_000 / STEP + 3).max(name.chars().count() as i64 * 13_000 / STEP + 1) * STEP;
    let tall = (left.len().max(right.len()) as i64 + 1) * STEP;
    let box_there = things(&root).iter().any(|t| t.room.0 .0 < at.0 + wide && at.0 < t.room.1 .0 && t.room.0 .1 < at.1 + tall && at.1 < t.room.1 .1);
    if box_there {
        return Err(format!("something is there already in the box from {}, {} to {}, {}. Choose another place with --at", mm(at.0), mm(at.1), mm(at.0 + wide), mm(at.1 + tall)));
    }
    let id = quarter_board::doc::uuid();
    let font = |just: &str| format!("(effects (font (size 1.27 1.27)) (justify {just}))");
    let mut sheet = format!(
        "(sheet (at {} {}) (size {} {}) (fields_autoplaced yes) (stroke (width 0.1524) (type solid)) (fill (color 0 0 0 0.0000)) (uuid {}) (property \"Sheetname\" {} (at {} {} 0) {}) (property \"Sheetfile\" {} (at {} {} 0) {})",
        mm(at.0), mm(at.1), mm(wide), mm(tall), quoted(&id), quoted(name), mm(at.0), mm(at.1 - 7_000), font("left bottom"), quoted(&child_name), mm(at.0), mm(at.1 + tall + 6_000), font("left top")
    );
    let mut said = vec![];
    for (side, x, turn, just) in [(&left, at.0, 180, "left"), (&right, at.0 + wide, 0, "right")] {
        for (k, (label, kind)) in side.iter().map(|p| (&p.0, &p.1)).enumerate() {
            let y = at.1 + (k as i64 + 1) * STEP;
            sheet += &format!(" (pin {} {kind} (at {} {} {turn}) {} (uuid {}))", quoted(label), mm(x), mm(y), font(just), quoted(&quarter_board::doc::uuid()));
            said.push(format!("{label} at {},{}", mm(x), mm(y)));
        }
    }
    // The page that comes after those that are there.
    let path = format!("/{}", root.uuid());
    let project = root.all("symbol").chain(root.all("sheet")).filter_map(|s| s.one("instances")).flat_map(|i| i.all("project")).map(|p| p.at(1).to_string()).next().unwrap_or_default();
    let page = before.sheets.len() + 1;
    sheet += &format!(" (instances (project {} (path {} (page \"{page}\")))))", quoted(&project), quoted(&path));

    // The parts of the child in the project: new references where the project has theirs.
    let all = |w: &crate::wired::Wired| w.units.iter().chain(&w.signs).map(|u| u.name.clone()).collect::<BTreeSet<String>>();
    if let Some(u) = alone.units.iter().find(|u| u.name.ends_with('?')) {
        return Err(format!("{} of {child_file} has no number yet. Run voltage annotate on it first", u.name));
    }
    let new: BTreeMap<String, String> = renamed(&all(&alone), &all(&before))?;
    let sheet_path = format!("{path}/{id}");
    for n in child.all("symbol") {
        let u = alone.units.iter().chain(&alone.signs).find(|u| u.id == n.uuid()).ok_or("a symbol of the child has no id, or its symbol is not in the file")?;
        let entry = format!("(path {} (reference {}) (unit {}))", quoted(&sheet_path), quoted(&new[&u.name]), u.unit);
        let i = n.one("instances").ok_or("a symbol of the child has no instances")?;
        if used {
            // The other places where this file is a sheet stay as they are.
            let p = i.all("project").next().ok_or("a symbol of the child is in no project")?;
            let end = p.place().end - 1;
            cuts.push((end..end, format!(" {entry}")));
        } else {
            cuts.push((i.place(), format!("(instances (project {} {entry}))", quoted(&project))));
            if let Some(v) = n.property(&["Reference"]).and_then(|p| p.items().get(2)) {
                cuts.push((v.place(), quoted(&new[&u.name])));
            }
        }
    }
    let child_new = cut(&child_text, cuts);
    let end = root.items().iter().find(|n| matches!(n.name(), "sheet_instances" | "symbol_instances" | "embedded_fonts")).map_or(root.place().end - 1, |n| n.place().start);
    let root_new = cut(&root_text, vec![(end..end, tidy(&sheet, 1).trim_start().to_string() + "\n\t")]);

    // Read back as a project.
    let after = crate::wired::read(&root_new, &|f| if f == child_name { Some(child_new.clone()) } else { files_beside(f) }).map_err(|e| format!("the project would not be read again, so nothing was written: {e}"))?;
    let k = after.sheets.iter().position(|s| *s == format!("/{name}/")).ok_or("the sheet would not be found again, so nothing was written")?;
    let (was, inside, now) = (pins(&before), pins(&alone), pins(&after));
    let olds = all(&before);
    let news: BTreeSet<String> = new.values().cloned().collect();
    let keep = |set: &BTreeSet<String>, n: &str| set.contains(n).then(|| n.to_string());
    if groups(&now, &|n| keep(&olds, n)) != groups(&was, &|n| Some(n.to_string())) {
        return Err("the sheet would connect nets of the root that are apart, so nothing was written. Look at its global labels and power symbols".into());
    }
    if groups(&now, &|n| keep(&news, n)) != groups(&inside, &|n| new.get(n).cloned()) {
        return Err("the root would connect nets of the sheet that are apart, so nothing was written. Look at its global labels and power symbols".into());
    }
    // Each pin is on the net of its label in the sheet.
    for (label, _) in &ports {
        let inner: BTreeSet<usize> = after.labels.iter().filter(|l| l.sheet == k && l.leads && !l.global && l.name == quarter_board::wired::plain(label)).map(|l| l.net).collect();
        let node = parse(&root_new)?;
        let pin = node.all("sheet").filter(|s| s.uuid() == id).flat_map(|s| s.all("pin")).find(|p| p.at(1) == label).map(Node::spot).ok_or("a pin would not be found again, so nothing was written")?;
        let outer = after.doors.iter().find(|d| d.0 == 0 && d.1 == pin).map(|d| d.2);
        if inner.len() != 1 || outer != inner.first().copied() {
            return Err(format!("the pin {label} would not be connected to its label, so nothing was written"));
        }
    }
    put(Path::new(child_file), &child_text, &child_new)?;
    if let Err(e) = put(Path::new(root_file), &root_text, &root_new) {
        // One without the other is no project.
        std::fs::write(child_file, &child_text).map_err(|f| format!("{e}; and {child_file} was not put back: {f}. It is kept as {child_file}.before"))?;
        return Err(e);
    }
    println!("Written: {child_file} is the sheet {name} of {root_file}, read back. Both are kept as they were with .before behind their names.");
    println!("Pins: {}.", said.join("; "));
    let changed: Vec<String> = new.iter().filter(|(a, b)| a != b && !a.starts_with('#')).map(|(a, b)| format!("{a} is now {b}")).collect();
    if !changed.is_empty() {
        println!("{}: {}.", if used { "In this use of the file" } else { "References" }, changed.join(", "));
    }
    Ok(0)
}
