//! `voltage stackup BOARD STACK.csv --to NEW.kicad_pcb` (row 76): the layers of a board from the table of its maker, with their thickness
//! and dielectric constant, and with `--rules` the constraints and net classes of its project.
//!
//! Only the list of layers, the stackup and the thickness are written anew, and in the project only what the table names. Everything else
//! stays letter by letter, and both files are read back before they are written.

use std::path::Path;

use quarter_board::node::{parse, quoted, tidy, Node};
use serde_json::{json, Value};

use crate::block::{cut, Cuts};
use crate::cmd::number;

pub const USAGE: &str = "usage: voltage stackup BOARD.kicad_pcb STACK.csv --to NEW.kicad_pcb [--rules RULES.csv] [--force]\n         writes the stackup of a board, and its design rules. STACK.csv, from top to bottom: Type,Thickness mm,Er,Loss,Material. Type is copper (a layer with traces), plane (a copper layer that is one), core, prepreg or mask; Er, the dielectric constant, is needed for core and prepreg. Layers are added when the table has more than the board; none is taken away. RULES.csv: Class,Rule,Value. For the class Board the rules are clearance, track, via, drill, ring, hole to hole, hole to copper and edge, in mm; for Default or a class of your own they are clearance, track, via, via drill, pair width and pair gap in mm, and nets, a list of net names with spaces. The rules go to NEW.kicad_pro, made from the project file beside BOARD; exit codes: 0 written and read back, 2 not done, and no file was written";

struct Row {
    kind: String,
    mm: f64,
    er: Option<f64>,
    loss: Option<f64>,
    material: String,
}

fn stack(file: &str) -> Result<Vec<Row>, String> {
    let table = crate::table::read(file, &["type", "thickness mm", "er", "loss", "material"], &["type", "thickness mm"])?;
    let mut out: Vec<Row> = vec![];
    for (k, r) in table.rows.iter().enumerate() {
        let line = format!("row {}", k + 1);
        let cell = |c: &str| number(file, &line, c, table.get(r, c));
        let kind = table.get(r, "type").to_lowercase();
        if !["copper", "plane", "core", "prepreg", "mask"].contains(&kind.as_str()) {
            return Err(format!("{file}: {line}: \"{kind}\" is not one of copper, plane, core, prepreg, mask"));
        }
        let mm = cell("thickness mm")?.filter(|v| *v > 0. && *v < 20.).ok_or_else(|| format!("{file}: {line} needs a thickness above 0 mm"))?;
        let (er, loss) = (cell("er")?, cell("loss")?);
        let sheet = kind == "core" || kind == "prepreg";
        if sheet && !er.is_some_and(|e| (1. ..=100.).contains(&e)) {
            return Err(format!("{file}: {line} needs a dielectric constant of 1 or more"));
        }
        if !sheet && kind != "mask" && (er.is_some() || loss.is_some()) {
            return Err(format!("{file}: {line} is copper and has a dielectric constant or a loss"));
        }
        if loss.is_some_and(|l| !(0. ..1.).contains(&l)) {
            return Err(format!("{file}: {line} has a loss that is not from 0 to 1"));
        }
        out.push(Row { kind, mm, er, loss, material: table.get(r, "material").to_string() });
    }
    let is_copper = |r: &Row| r.kind == "copper" || r.kind == "plane";
    let n = out.iter().filter(|r| is_copper(r)).count();
    if n < 2 || n % 2 == 1 || n > 32 {
        return Err(format!("{file} has {n} copper layers, and a board has 2, 4, 6 and so on up to 32"));
    }
    let inner = |k: usize| out[..k].iter().any(is_copper) && out[k + 1..].iter().any(is_copper);
    for (k, r) in out.iter().enumerate() {
        if r.kind == "mask" && k != 0 && k != out.len() - 1 {
            return Err(format!("{file}: a mask is the first or the last row"));
        }
        if (r.kind == "core" || r.kind == "prepreg") && !inner(k) {
            return Err(format!("{file}: row {} is a {} outside of the copper", k + 1, r.kind));
        }
        if is_copper(r) && out.get(k + 1).is_some_and(is_copper) {
            return Err(format!("{file}: nothing is between the copper of rows {} and {}", k + 1, k + 2));
        }
    }
    Ok(out)
}

/// The names of the copper layers of a board with so many.
fn copper(n: usize) -> Vec<String> {
    (0..n).map(|i| if i == 0 { "F.Cu".into() } else if i == n - 1 { "B.Cu".into() } else { format!("In{i}.Cu") }).collect()
}

fn sheet(r: &Row) -> String {
    let more = |k: &str, v: Option<f64>| v.map_or(String::new(), |v| format!(" ({k} {v})"));
    let material = if r.material.is_empty() { String::new() } else { format!(" (material {})", quoted(&r.material)) };
    format!("(thickness {}){material}{}{}", r.mm, more("epsilon_r", r.er), more("loss_tangent", r.loss))
}

/// The stackup as KiCad writes it. `keep` is what stood at the end of the old one.
fn written(rows: &[Row], keep: &str) -> String {
    let names = copper(rows.iter().filter(|r| r.kind == "copper" || r.kind == "plane").count());
    let mut o = String::from("(stackup");
    let (mut c, mut d, mut k) = (0, 0, 0);
    while k < rows.len() {
        let r = &rows[k];
        match r.kind.as_str() {
            "mask" => o += &format!(" (layer {} (type {}) {})", if k == 0 { "\"F.Mask\"" } else { "\"B.Mask\"" }, if k == 0 { "\"Top Solder Mask\"" } else { "\"Bottom Solder Mask\"" }, sheet(r)),
            "copper" | "plane" => {
                o += &format!(" (layer {} (type \"copper\") (thickness {}))", quoted(&names[c]), r.mm);
                c += 1;
            }
            kind => {
                d += 1;
                o += &format!(" (layer \"dielectric {d}\" (type \"{kind}\") {}", sheet(r));
                // Sheets that lie on each other are one dielectric of several.
                while rows.get(k + 1).is_some_and(|n| n.kind == "core" || n.kind == "prepreg") {
                    k += 1;
                    o += &format!(" addsublayer {}", sheet(&rows[k]));
                }
                o.push(')');
            }
        }
        k += 1;
    }
    format!("{o} {keep})")
}

const BOARD: [(&str, &str); 8] = [("clearance", "min_clearance"), ("track", "min_track_width"), ("via", "min_via_diameter"), ("drill", "min_through_hole_diameter"), ("ring", "min_via_annular_width"), ("hole to hole", "min_hole_to_hole"), ("hole to copper", "min_hole_clearance"), ("edge", "min_copper_edge_clearance")];
const CLASS: [(&str, &str); 6] = [("clearance", "clearance"), ("track", "track_width"), ("via", "via_diameter"), ("via drill", "via_drill"), ("pair width", "diff_pair_width"), ("pair gap", "diff_pair_gap")];

/// The project with the rules of the table, and each rule in words.
fn rules(file: &str, project: &mut Value) -> Result<Vec<String>, String> {
    let table = crate::table::read(file, &["class", "rule", "value"], &["class", "rule", "value"])?;
    let mut said = vec![];
    let mut seen = std::collections::BTreeSet::new();
    for r in &table.rows {
        let (class, rule, value) = (table.get(r, "class"), table.get(r, "rule").to_lowercase(), table.get(r, "value"));
        if class.is_empty() || !seen.insert((class.to_string(), rule.clone())) {
            return Err(format!("{file}: a row has no class, or {class} has two rows {rule}"));
        }
        let mm = || number(file, &format!("{class}, {rule}"), "Value", value)?.filter(|v| *v >= 0. && *v < 1000.).ok_or_else(|| format!("{file}: {class}, {rule} needs a value in mm"));
        let known = |all: &[(&str, &'static str)]| all.iter().find(|k| k.0 == rule).map(|k| k.1).ok_or_else(|| format!("{file}: {class} has no rule \"{rule}\"; it has {}", all.iter().map(|k| k.0).collect::<Vec<_>>().join(", ")));
        let root = project.as_object_mut().ok_or("the project file is not a KiCad project")?;
        if class.eq_ignore_ascii_case("board") {
            let (key, v) = (known(&BOARD)?, mm()?);
            let place = root.entry("board").or_insert_with(|| json!({})).as_object_mut().and_then(|b| b.entry("design_settings").or_insert_with(|| json!({})).as_object_mut()).and_then(|d| d.entry("rules").or_insert_with(|| json!({})).as_object_mut()).ok_or("the project file has no list of rules where KiCad has it")?;
            place.insert(key.into(), json!(v));
            said.push(format!("Board {rule} {v} mm"));
            continue;
        }
        let nets = root.entry("net_settings").or_insert_with(|| json!({})).as_object_mut().ok_or("the project file has no net settings where KiCad has them")?;
        let classes = nets.entry("classes").or_insert_with(|| json!([])).as_array_mut().ok_or("the project file has no net classes where KiCad has them")?;
        if !classes.iter().any(|c| c["name"] == class) {
            // A new class begins as the default one.
            let mut new = classes.iter().find(|c| c["name"] == "Default").cloned().ok_or("the project file has no net class Default. Open and save the board in KiCad first")?;
            new["name"] = json!(class);
            if new.get("priority").is_some() {
                new["priority"] = json!(classes.len() - 1);
            }
            classes.push(new);
        }
        if rule == "nets" {
            if class == "Default" || value.is_empty() {
                return Err(format!("{file}: {class}, nets: a class of your own and the names of its nets are needed"));
            }
            let list = nets.entry("netclass_patterns").or_insert_with(|| json!([]));
            if list.is_null() {
                *list = json!([]);
            }
            let list = list.as_array_mut().ok_or("the project file has no list of nets by class where KiCad has it")?;
            for n in value.split_whitespace() {
                list.retain(|p| p["pattern"] != n);
                list.push(json!({"netclass": class, "pattern": n}));
            }
            said.push(format!("{class} nets {value}"));
            continue;
        }
        let (key, v) = (known(&CLASS)?, mm()?);
        let c = classes.iter_mut().find(|c| c["name"] == class).ok_or("a net class was lost")?;
        c[key] = json!(v);
        said.push(format!("{class} {rule} {v} mm"));
    }
    Ok(said)
}

/// The number of a layer: KiCad 9 counts F.Cu 0, B.Cu 2, In1.Cu 4; before that B.Cu was 31 and In1.Cu 1.
fn numbered(back: &str, inner: usize) -> Result<usize, String> {
    match back {
        "31" => Ok(inner),
        "2" => Ok(2 * inner + 2),
        n => Err(format!("the layer B.Cu has the number {n}, which no KiCad gives it")),
    }
}

/// Called by [`crate::coupons::run`], which has the command `stackup` and sees that a board is asked for.
pub(crate) fn run(mut args: impl Iterator<Item = String>) -> Result<i32, String> {
    let (mut files, mut to, mut rules_file, mut force) = (vec![], None, None, false);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--to" => to = Some(crate::cmd::next(&a, &mut args)?),
            "--rules" => rules_file = Some(crate::cmd::next(&a, &mut args)?),
            "--force" => force = true,
            x if x.starts_with("--") => return Err(USAGE.into()),
            _ => files.push(a),
        }
    }
    let ([file, stack_file], Some(to)) = (files.as_slice(), to) else { return Err(USAGE.into()) };
    if !to.ends_with(".kicad_pcb") {
        return Err(format!("{to} does not end with .kicad_pcb"));
    }
    let board = crate::pcb::load(file.as_ref())?;
    let text = String::from_utf8(board.bytes.clone()).map_err(|_| format!("{file} is not UTF-8 text"))?;
    let rows = stack(stack_file)?;
    let root = parse(&text)?;
    let layers = root.one("layers").ok_or_else(|| format!("{file} has no list of layers"))?;
    let is_copper = |r: &&Row| r.kind == "copper" || r.kind == "plane";
    let names = copper(rows.iter().filter(is_copper).count());
    let there: Vec<&Node> = layers.items().iter().skip(1).filter(|l| l.at(1).ends_with(".Cu")).collect();
    if let Some(l) = there.iter().find(|l| !names.iter().any(|n| n == l.at(1))) {
        return Err(format!("the board has the layer {} and {stack_file} has {} copper layers. Take layers away in KiCad", l.at(1), names.len()));
    }
    let back = there.iter().find(|l| l.at(1) == "B.Cu").ok_or_else(|| format!("{file} has no layer B.Cu"))?;
    let mut cuts: Cuts = vec![];
    let mut added = String::new();
    for (k, (name, row)) in names.iter().zip(rows.iter().filter(is_copper)).enumerate() {
        let kind = if row.kind == "plane" { "power" } else { "signal" };
        match there.iter().find(|l| l.at(1) == name) {
            // Mixed and jumper layers stay what they are, unless they are said to be a plane.
            Some(l) => {
                if (l.at(2) == "power") != (kind == "power") {
                    cuts.push((l.items().get(2).ok_or("a layer has no type")?.place(), kind.into()));
                }
            }
            None => added += &format!("({} {} {kind})\n\t\t", numbered(back.at(0), k)?, quoted(name)),
        }
    }
    let at = back.place().start;
    cuts.push((at..at, added));
    let setup = root.one("setup").ok_or_else(|| format!("{file} has no setup. Open and save it in KiCad first"))?;
    let old = setup.one("stackup");
    let mut keep: Vec<&str> = old.iter().flat_map(|s| s.items().iter()).filter(|n| !n.items().is_empty() && n.name() != "layer").map(|n| &text[n.place()]).collect();
    if keep.is_empty() {
        keep = vec!["(copper_finish \"None\")", "(dielectric_constraints no)"];
    }
    let new = tidy(&written(&rows, &keep.join(" ")), 2).trim_start().to_string();
    match old {
        Some(s) => cuts.push((s.place(), new)),
        None => {
            let after = setup.items()[0].place().end;
            cuts.push((after..after, format!("\n\t\t{new}")));
        }
    }
    let total: f64 = rows.iter().map(|r| r.mm).sum();
    let shown = format!("{:.4}", total).trim_end_matches('0').trim_end_matches('.').to_string();
    match root.one("general").and_then(|g| g.one("thickness")).and_then(|t| t.items().get(1)) {
        Some(t) => cuts.push((t.place(), shown.clone())),
        None => {
            let general = root.one("general").ok_or_else(|| format!("{file} does not say how thick the board is. Open and save it in KiCad first"))?;
            let end = general.items()[0].place().end;
            cuts.push((end..end, format!(" (thickness {shown})")));
        }
    }
    let made = cut(&text, cuts);
    // Read back: the layers and what is between them, and everything else as it was.
    let now = crate::pcb::read(&made).map_err(|e| format!("the board would not be read again, so nothing was written: {e}"))?;
    let new_root = parse(&made)?;
    let stands: Vec<f64> = new_root.one("setup").and_then(|s| s.one("stackup")).into_iter().flat_map(|s| s.all("layer")).flat_map(|l| l.all("thickness")).filter_map(|t| t.at(1).parse().ok()).collect();
    let same = stands.len() == rows.len() && stands.iter().zip(&rows).all(|(a, r)| *a == r.mm);
    if !same || now.copper != names.len() || (now.thickness - total).abs() > 1e-4 || now.feet.len() != board.feet.len() || now.tracks.len() != board.tracks.len() || now.fills.len() != board.fills.len() {
        return Err("the stackup would not be read back as it was asked for, so nothing was written".into());
    }
    let project = match rules_file {
        None => None,
        Some(rules_file) => {
            let beside = Path::new(file).with_extension("kicad_pro");
            let text = quarter_report::read_text(&beside, crate::csv::LARGEST_CAPTURE).map_err(|e| format!("{} was not opened: {e}. The rules of a board are in its project", beside.display()))?;
            let mut v: Value = serde_json::from_str(&text).map_err(|e| format!("{} was not read: {e}", beside.display()))?;
            let said = rules(&rules_file, &mut v)?;
            let out = serde_json::to_string_pretty(&v).map_err(|e| e.to_string())? + "\n";
            Some((Path::new(&to).with_extension("kicad_pro"), out, said))
        }
    };
    let put = |p: &Path, text: &str| {
        let mut open = std::fs::OpenOptions::new();
        if force { open.write(true).create(true).truncate(true) } else { open.write(true).create_new(true) };
        open.open(p).and_then(|mut o| std::io::Write::write_all(&mut o, text.as_bytes())).map_err(|e| format!("{} was not written: {e}. A file that is there is replaced with --force only", p.display()))
    };
    if let Some((p, ..)) = &project {
        if p.exists() && !force {
            return Err(format!("{} is there already. It is replaced with --force only", p.display()));
        }
    }
    put(Path::new(&to), &made)?;
    println!("Written: {to}, read back: {} copper layers, {shown} mm thick.", names.len());
    if let Some((p, text, said)) = project {
        put(&p, &text)?;
        println!("Written: {}: {}.", p.display(), said.join("; "));
    }
    println!("Compare the table with the stackup that your board maker confirms. voltage impedance gives the width of a trace on it.");
    Ok(0)
}
