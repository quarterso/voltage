//! `voltage bom SCHEMATIC.kicad_sch`: the parts list (BOM) of a KiCad schematic with all its sheets.
//!
//! Every symbol placed on every sheet is counted, and a sheet that is used twice counts twice, with the references KiCad
//! gave each use. The parts are put on one line for each value, footprint, manufacturer and part numbers (the maker's and
//! the LCSC number), with their references and how many. What is left out is said, with why: power symbols, parts marked do
//! not fit (DNP), parts that are excluded from the BOM. What could not be read is said too, and then the BOM is not called
//! whole. A field that differs inside one line, and that the file does not carry, is Not checked.
//!
//! The lines are in the form that Voltage's own BOM reader reads ([`crate::bom::read`]), so a BOM made here can be compared
//! with another one. The CSV file is read back before anybody is told that it was written.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt::Write;
use std::path::{Path, PathBuf};

use quarter_board::node::{parse, Node};
use serde_json::json;

use crate::board_check::order;

pub const USAGE: &str = "usage: voltage bom SCHEMATIC.kicad_sch|PROJECT [--to BOM.csv] [--compare OTHER.csv] [--json] [--force]\n         the parts list (BOM) of a KiCad schematic with all its sheets: one line for each value, footprint, manufacturer, part number and LCSC number, with its references and quantity, and the rated voltage when the schematic has it. A sheet that is used twice counts twice. Left out, and said: power symbols, parts marked do not fit (DNP), parts excluded from the BOM. Name the first sheet of the design. --to writes it as CSV, which is read back first; nothing is written while a part has no reference yet. --compare holds it against another BOM by reference: value, footprint, part numbers, manufacturer and rated voltage. A column that only one of the two fills is said once, and the result is then not a pass. Exit codes: 0 fine, 2 could not run, 3 something is wrong (two parts with one reference; with --compare, a difference), 5 something not checked (a sheet not read, a part without a footprint or a value, a part without a reference yet, a field that differs inside one line, units of one part marked two ways, a DNP field that is not clear, a column that --compare could not compare)";

/// More sheets than any real design has. A file that holds itself in a loop stops here at the latest.
const MOST_SHEETS: usize = 500;

/// The names of the field of the manufacturer, of its part number, and of the number at LCSC. The first maker and the first
/// part number a symbol has are taken; a part number under a later name that says something else is kept beside them.
const MAKER: &[&str] = &["Manufacturer", "Mfg", "Mfr", "Manufacturer_Name", "Manufacturer Name", "MFR", "Mfr Name"];
const NUMBER: &[&str] = &["MPN", "Manufacturer Part Number", "Manufacturer_Part_Number", "Mfr. Part #", "MFR_PN", "Mfr PN", "Mfg PN", "Part Number", "PartNumber", "MfrNo"];
const LCSC: &[&str] = &["LCSC", "LCSC Part", "LCSC Part #", "LCSC Part Number"];

/// The fields that are compared inside one line: all but KiCad's own, the simulator's, and those that make the line.
fn own_field(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    !n.starts_with("ki_")
        && !n.starts_with("sim.")
        && !["reference", "value", "footprint", "description", "sheetname", "sheetfile", "sheet name", "sheet file", "dnp", "intersheetrefs", "intersheet references"].contains(&n.as_str())
        && !NUMBER.iter().chain(LCSC).any(|m| m.eq_ignore_ascii_case(name))
}

/// One line of the BOM: the parts that are the same, and their references.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Line {
    pub references: Vec<String>,
    pub value: String,
    pub footprint: String,
    pub manufacturer: String,
    pub part_number: String,
    pub lcsc: String,
    /// Part numbers under other field names that say something else than `part_number`.
    pub other_numbers: String,
    /// The rated voltage, when all parts of the line have the same one. When they do not, the line is Not checked.
    pub rated_voltage: String,
}

impl Line {
    pub fn quantity(&self) -> usize {
        self.references.len()
    }
}

/// The BOM of a schematic with its sheets, and what is to be said about it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Made {
    /// The file name of the first sheet.
    pub name: String,
    /// Every use of a sheet, by its names: "/", "/IO_Banks/", "/IO_Banks/IO_Buffer_A/".
    pub sheets: Vec<String>,
    /// Symbols placed over all uses of all sheets, power symbols and the units of one chip each counted.
    pub symbols: usize,
    pub lines: Vec<Line>,
    /// The rated voltage of each part that names one, by reference, for a compare with another BOM.
    pub ratings: BTreeMap<String, String>,
    /// Left out: power symbols and power flags, one for each place, by reference.
    pub power: Vec<String>,
    /// Left out: other symbols whose reference begins with #, such as a logo.
    pub aids: Vec<String>,
    /// Left out: marked do not fit (DNP), as KiCad marks it or by a field DNP.
    pub dnp: Vec<String>,
    /// Left out: marked "exclude from BOM" in KiCad.
    pub excluded: Vec<String>,
    /// What makes the BOM wrong: two parts with one reference.
    pub wrong: Vec<String>,
    /// What was not read, or is in the BOM without being sure. With any of these the BOM is not called whole.
    pub not_checked: Vec<String>,
    /// What a person should know, and that does not change the counts.
    pub notes: Vec<String>,
    /// A sheet was not followed: then nothing is written, as the BOM would miss its parts.
    pub incomplete: bool,
    /// Symbols that have no reference yet. With any, nothing is written: the quantities may be wrong.
    pub unnumbered: usize,
}

/// One symbol in one use of a sheet.
#[derive(Clone)]
struct Placed {
    reference: String,
    unit: String,
    symbol: String,
    value: String,
    footprint: String,
    manufacturer: String,
    part_number: String,
    lcsc: String,
    other_numbers: String,
    fields: BTreeMap<String, String>,
    sheet: String,
    dnp: bool,
    /// What a field DNP says where it says neither yes nor no.
    unclear: Option<String>,
    excluded: bool,
    off_board: bool,
}

/// A use of a sheet: its file, the ids of the sheet boxes above it, its name, and the files above it.
struct Visit {
    tree: Option<usize>,
    folder: String,
    ids: String,
    name: String,
    above: Vec<String>,
    /// The sheet box, or one above it, is marked so: all parts below are.
    dnp: bool,
    unclear: Option<String>,
    excluded: bool,
    off_board: bool,
}

/// A property, by any of these names, with any case.
fn field(n: &Node, names: &[&str]) -> String {
    n.all("property").find(|p| names.iter().any(|x| p.at(1).eq_ignore_ascii_case(x))).map(|p| p.at(2).trim().to_string()).unwrap_or_default()
}

/// A file name seen from the first sheet's folder, without "." and "folder/..", so that two spellings of one file are one.
fn beside(folder: &str, file: &str) -> String {
    let full = if folder.is_empty() || file.starts_with('/') { file.to_string() } else { format!("{folder}/{file}") };
    let mut out: Vec<&str> = vec![];
    for step in full.split('/') {
        match step {
            "." => {}
            "" if !out.is_empty() => {}
            ".." if out.last().is_some_and(|l| !matches!(*l, "" | "..")) => {
                out.pop();
            }
            s => out.push(s),
        }
    }
    out.join("/")
}

/// A schematic file as a whole: a bracket too many would end it early, and what follows would be dropped without a word.
fn whole(text: &str) -> Result<Node<'_>, String> {
    let root = parse(text)?;
    if !text[root.place().end..].trim().is_empty() {
        return Err("there is unexpected text after the last bracket".into());
    }
    Ok(root)
}

/// The sheet paths that the references of a placed symbol are for.
fn paths<'a>(s: &'a Node<'a>) -> impl Iterator<Item = &'a str> {
    s.one("instances").into_iter().flat_map(|i| i.all("project")).flat_map(|p| p.all("path")).map(|p| p.at(1))
}

/// The path of the first sheet, as the references on its parts have it. Its number is that of the file, or another one after
/// the file was saved under a new name: then the one that most of its parts have. None when this file is a sheet that another
/// one shows: then its parts have only longer paths, or, before KiCad 7, no references of their own.
fn first_path(root: &Node) -> Option<String> {
    let own = format!("/{}", root.uuid());
    let mut seen: BTreeMap<&str, usize> = BTreeMap::new();
    for p in root.all("symbol").flat_map(|s| paths(s)) {
        *seen.entry(p).or_default() += 1;
    }
    let six = root.one("version").and_then(|v| v.at(1).parse::<u32>().ok()).is_some_and(|v| v <= 20211123);
    if seen.is_empty() {
        return (!(six && root.one("symbol_instances").is_none() && root.one("symbol").is_some())).then_some(own);
    }
    if seen.contains_key(own.as_str()) {
        return Some(own);
    }
    seen.into_iter().filter(|(p, _)| p.matches('/').count() == 1).max_by_key(|(_, n)| *n).map(|(p, _)| p.to_string())
}

/// What the fields of these names say, each thing once.
fn said_by(s: &Node, names: &[&str]) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for v in names.iter().map(|n| field(s, &[*n])).filter(|v| !matches!(v.as_str(), "" | "~")) {
        if !out.contains(&v) {
            out.push(v);
        }
    }
    out
}

/// The rated voltage that the fields of a part name. Two fields that do not say the same are both kept.
fn rating(fields: &BTreeMap<String, String>) -> String {
    let says: BTreeSet<&str> = fields.iter().filter(|(n, _)| crate::bom::rates(n)).map(|(_, v)| v.as_str()).collect();
    says.into_iter().collect::<Vec<_>>().join("; ")
}

fn folder_of(file: &str) -> String {
    file.rsplit_once('/').map_or(String::new(), |f| f.0.to_string())
}

/// The files that the sheet boxes of a sheet name, seen from the folder of the first sheet.
fn boxes(root: &Node, folder: &str) -> Vec<String> {
    root.all("sheet").map(|s| field(s, &["Sheetfile", "Sheet file"])).filter(|f| !f.is_empty()).map(|f| beside(folder, &f)).collect()
}

/// Whether "(dnp yes)", "(dnp)" in older files, or a field DNP marks it do not fit. A field that says neither that clearly
/// nor no, such as "Fit", does not mark it: what it says is given back, so that it can be said. In a do not fit, spaces,
/// hyphens and underscores do not count: "Do-not-stuff" is "DoNotStuff".
fn not_fitted(s: &Node) -> (bool, Option<String>) {
    let marked = s.one("dnp").is_some_and(|d| matches!(d.at(1), "yes" | "true" | ""));
    let said = s.all("property").find(|p| p.at(1).eq_ignore_ascii_case("DNP")).map_or("", |p| p.at(2).trim());
    let low = said.to_ascii_lowercase();
    if matches!(low.as_str(), "" | "~" | "no" | "n" | "0" | "false") {
        return (marked, None);
    }
    match low.replace([' ', '-', '_'], "").as_str() {
        "yes" | "y" | "true" | "1" | "x" | "dnp" | "dnf" | "dni" | "dnm" | "dns" | "dnl" | "nf" | "nofit" | "nopop" | "nostuff" | "notfitted" | "notpopulated" | "donotfit" | "donotpopulate" | "donotplace" | "donotmount" | "donotinstall" | "donotstuff" | "donotload" => (true, None),
        _ => (marked, Some(said.to_string())),
    }
}

/// Makes the BOM of a schematic. `name` is the file name of the first sheet and `text` its text; `open` gives the other
/// sheets by their names, seen from its folder. Refused only when the first sheet cannot be read: a sheet below it that
/// cannot be read is said, and its parts are missing.
pub fn make(name: &str, text: &str, open: &dyn Fn(&str) -> Option<String>) -> Result<Made, String> {
    let root = whole(text).map_err(|e| format!("{name} was not read: {e}"))?;
    if root.name() != "kicad_sch" {
        return Err(format!("{name} is not a KiCad schematic of version 6 or later"));
    }
    let another = || format!("{name} is not the first sheet of its design: another sheet shows it, and the references on its parts are for use there. A BOM of it alone would count one use of it at most. Open the first sheet of the project");
    let first = first_path(&root).ok_or_else(another)?;
    let top = beside("", name);
    // Each other sheet file once, as text, or why it could not be read. The trees only borrow the texts.
    let mut texts: Vec<(String, Result<String, String>)> = vec![];
    let mut todo: Vec<String> = boxes(&root, "");
    todo.reverse();
    while let Some(f) = todo.pop() {
        if f == top || texts.iter().any(|t| t.0 == f) {
            continue;
        }
        if texts.len() >= MOST_SHEETS {
            break;
        }
        let Some(t) = open(&f) else {
            texts.push((f, Err("it is not there, or it lies outside the folder of the project".into())));
            continue;
        };
        let more: Result<Vec<String>, String> = match whole(&t) {
            Ok(r) if r.name() == "kicad_sch" => Ok(boxes(&r, &folder_of(&f))),
            Ok(_) => Err("it is not a KiCad schematic of version 6 or later".into()),
            Err(e) => Err(e),
        };
        match more {
            Ok(mut more) => {
                more.reverse();
                todo.extend(more);
                texts.push((f, Ok(t)));
            }
            Err(e) => texts.push((f, Err(e))),
        }
    }
    let trees: Vec<Option<Node>> = texts.iter().map(|(_, t)| t.as_ref().ok().and_then(|t| parse(t).ok())).collect();
    // Version 6 keeps the references of all parts in the first file.
    let old: HashMap<&str, &Node> = root.one("symbol_instances").map_or(HashMap::new(), |s| s.all("path").map(|p| (p.at(1), p)).collect());
    let mut made = Made { name: name.to_string(), ..Made::default() };
    let mut placed: Vec<Placed> = vec![];
    let mut visits = vec![Visit { tree: None, folder: String::new(), ids: String::new(), name: "/".into(), above: vec![top.clone()], dnp: false, unclear: None, excluded: false, off_board: false }];
    let (mut k, mut too_many) = (0, false);
    // Whether any symbol has references for a sheet path, and whether any has them for a place where it is here.
    let (mut carried, mut matched) = (false, false);
    while k < visits.len() {
        let v = &visits[k];
        let t: &Node = match v.tree {
            None => &root,
            Some(i) => trees[i].as_ref().expect("only sheets that were read are visited"),
        };
        made.sheets.push(v.name.clone());
        let mut below = vec![];
        for b in t.all("sheet") {
            let at = format!("{}{}/", v.name, field(b, &["Sheetname", "Sheet name"]));
            let given = field(b, &["Sheetfile", "Sheet file"]);
            if given.is_empty() {
                made.not_checked.push(format!("The sheet box {at} names no file, so nothing of it is in this BOM"));
                made.incomplete = true;
                continue;
            }
            let file = beside(&v.folder, &given);
            if v.above.contains(&file) {
                made.not_checked.push(format!("The sheet {at} uses {file}, which is already above it ({}), so it would hold itself without end. It was not followed, and KiCad does not allow it either", v.above.join(" > ")));
                made.incomplete = true;
                continue;
            }
            match texts.iter().position(|x| x.0 == file) {
                Some(i) if trees[i].is_some() => {
                    let mut above = v.above.clone();
                    above.push(file.clone());
                    let says_no = |k: &str| b.one(k).is_some_and(|x| x.at(1) == "no");
                    let ((dnp, unclear), excluded, off_board) = (not_fitted(b), says_no("in_bom"), says_no("on_board"));
                    for (now, before, what) in [(dnp, v.dnp, "do not fit (DNP)"), (excluded, v.excluded, "left out of the BOM")] {
                        if now && !before {
                            made.notes.push(format!("The sheet {at} is marked {what}, so all its parts are left out"));
                        }
                    }
                    below.push(Visit { tree: Some(i), folder: folder_of(&file), ids: format!("{}/{}", v.ids, b.uuid()), name: at, above, dnp: v.dnp || dnp, unclear: unclear.or_else(|| v.unclear.clone()), excluded: v.excluded || excluded, off_board: v.off_board || off_board });
                }
                Some(i) => {
                    let why = texts[i].1.as_ref().err().cloned().unwrap_or_else(|| "it could not be read".into());
                    made.not_checked.push(format!("The sheet {at} ({file}) was not read: {}. Its parts are not in this BOM", why.trim_end_matches('.')));
                    made.incomplete = true;
                }
                None => {
                    made.not_checked.push(format!("The sheet {at} ({file}) was not read: the design has more than {MOST_SHEETS} sheet files. Its parts are not in this BOM"));
                    made.incomplete = true;
                }
            }
        }
        let here = format!("{first}{}", v.ids);
        let libs: HashMap<&str, &Node> = t.one("lib_symbols").map_or(HashMap::new(), |l| l.all("symbol").map(|s| (s.at(1), s)).collect());
        for s in t.all("symbol") {
            made.symbols += 1;
            // The same sheet can be used twice, and then its parts have another reference each time.
            let now = s.one("instances").and_then(|i| i.all("project").flat_map(|p| p.all("path")).find(|p| p.at(1) == here));
            let then = format!("{}/{}", v.ids, s.uuid());
            let kept = old.get(then.as_str()).copied().filter(|_| now.is_none());
            carried |= paths(s).next().is_some();
            matched |= now.is_some() || kept.is_some();
            let place = now.or(kept);
            let said = |what: &str| place.and_then(|p| p.one(what)).map(|r| r.at(1).trim().to_string()).filter(|r| !r.is_empty());
            // Version 6 keeps the value and the footprint of each use of a sheet in the first file, too.
            let used = |what: &str, name: &str| kept.and_then(|_| said(what)).unwrap_or_else(|| field(s, &[name]));
            let reference = said("reference").unwrap_or_else(|| field(s, &["Reference"]));
            let symbol = s.one("lib_id").map_or("", |l| l.at(1)).to_string();
            let lib = s.one("lib_name").map_or(symbol.as_str(), |l| l.at(1));
            let power = libs.get(lib).is_some_and(|d| d.one("power").is_some()) || symbol.starts_with("power:");
            if power {
                made.power.push(reference);
                continue;
            }
            if reference.starts_with('#') {
                made.aids.push(reference);
                continue;
            }
            let manufacturer = said_by(s, MAKER).into_iter().next().unwrap_or_default();
            let mut numbers = said_by(s, NUMBER).into_iter();
            let part_number = numbers.next().unwrap_or_default();
            let fields: BTreeMap<String, String> = s
                .all("property")
                .filter(|p| own_field(p.at(1)) && !matches!(p.at(2).trim(), "" | "~"))
                .filter(|p| !(MAKER.iter().any(|m| m.eq_ignore_ascii_case(p.at(1))) && p.at(2).trim() == manufacturer))
                .map(|p| (p.at(1).to_string(), p.at(2).trim().to_string()))
                .collect();
            let (dnp, unclear) = not_fitted(s);
            placed.push(Placed {
                reference,
                unit: said("unit").or_else(|| s.one("unit").map(|u| u.at(1).to_string())).unwrap_or_else(|| "1".into()),
                symbol,
                value: used("value", "Value"),
                footprint: used("footprint", "Footprint"),
                manufacturer,
                part_number,
                lcsc: said_by(s, LCSC).join("; "),
                other_numbers: numbers.collect::<Vec<_>>().join("; "),
                fields,
                sheet: v.name.clone(),
                dnp: v.dnp || dnp,
                unclear: unclear.or_else(|| v.unclear.clone()),
                excluded: v.excluded || s.one("in_bom").is_some_and(|x| x.at(1) == "no"),
                off_board: v.off_board || s.one("on_board").is_some_and(|x| x.at(1) == "no"),
            });
        }
        let room = MOST_SHEETS.saturating_sub(visits.len());
        if below.len() > room {
            if !too_many {
                made.not_checked.push(format!("The design has more than {MOST_SHEETS} sheets, so the rest were not followed. Their parts are not in this BOM"));
            }
            (too_many, made.incomplete) = (true, true);
            below.truncate(room);
        }
        visits.extend(below);
        k += 1;
    }
    if carried && !matched {
        return Err(another());
    }
    gather(&mut made, placed);
    Ok(made)
}

/// One part: the units of one chip are one part. Several parts of one reference are wrong.
fn gather(made: &mut Made, placed: Vec<Placed>) {
    let mut by: BTreeMap<String, Vec<Placed>> = BTreeMap::new();
    let mut unnumbered = vec![];
    let mut parts: Vec<Placed> = vec![];
    for p in placed {
        if p.reference.is_empty() || p.reference.ends_with('?') {
            unnumbered.push(format!("{} on {}", if p.reference.is_empty() { "a part" } else { &p.reference }, p.sheet));
            parts.push(p);
        } else {
            by.entry(p.reference.clone()).or_default().push(p);
        }
    }
    // Where the units of one part do not say the same: footprints, and the rest.
    let (mut forms, mut odd): (BTreeSet<String>, BTreeSet<String>) = Default::default();
    // Parts whose units are not marked the same.
    let mut halves = vec![];
    for (reference, units) in by {
        // The units of one chip have one symbol and one value. Each kind of them is as many parts as its unit that is drawn
        // most often.
        let mut kinds: Vec<(Vec<Placed>, BTreeMap<String, usize>)> = vec![];
        for u in units {
            match kinds.iter_mut().find(|(k, _)| k[0].symbol == u.symbol && k[0].value == u.value) {
                Some((k, count)) => {
                    *count.entry(u.unit.clone()).or_default() += 1;
                    k.push(u);
                }
                None => {
                    let count = BTreeMap::from([(u.unit.clone(), 1)]);
                    kinds.push((vec![u], count));
                }
            }
        }
        let many: usize = kinds.iter().map(|(_, c)| c.values().copied().max().unwrap_or(1)).sum();
        if many > 1 {
            let said = kinds.iter().map(|(k, _)| {
                let on: BTreeSet<&str> = k.iter().map(|u| u.sheet.as_str()).collect();
                format!("{} on {}", if k[0].value.is_empty() { "no value" } else { &k[0].value }, on.into_iter().collect::<Vec<_>>().join(" and "))
            }).collect::<Vec<_>>().join("; ");
            made.wrong.push(format!("{reference} is {many} parts ({said})"));
        }
        for (units, count) in kinds {
            let times = count.values().copied().max().unwrap_or(1);
            // One unit marked leaves the whole part out, and never without a word. Two parts with one reference are said above.
            type Mark = fn(&Placed) -> bool;
            let marks: [(Mark, &str); 2] = [(|u| u.dnp, "do not fit (DNP)"), (|u| u.excluded, "left out of the BOM")];
            for (marked, what) in marks {
                let which = |yes: bool| units.iter().filter(|u| marked(u) == yes).map(|u| format!("unit {} on {}", u.unit, u.sheet)).collect::<Vec<_>>().join(" and ");
                let (with, without) = (which(true), which(false));
                if times == 1 && !with.is_empty() && !without.is_empty() {
                    halves.push(format!("{reference} (marked {what}: {with}; not marked: {without})"));
                }
            }
            let mut it = units.into_iter();
            let mut first = it.next().expect("a kind has a unit");
            for u in it {
                if first.footprint.is_empty() {
                    first.footprint = u.footprint.clone();
                } else if !u.footprint.is_empty() && u.footprint != first.footprint {
                    forms.insert(format!("{reference} ({} and {})", first.footprint, u.footprint));
                }
                let mut take = |what: &str, to: &mut String, from: &str| {
                    if to.is_empty() {
                        *to = from.into();
                    } else if !from.is_empty() && from != to.as_str() {
                        odd.insert(format!("{reference} {what} ({to} and {from})"));
                    }
                };
                take("manufacturer", &mut first.manufacturer, &u.manufacturer);
                take("MPN", &mut first.part_number, &u.part_number);
                take("LCSC", &mut first.lcsc, &u.lcsc);
                take("other part number", &mut first.other_numbers, &u.other_numbers);
                for (k, v) in &u.fields {
                    take(&format!("field {k}"), first.fields.entry(k.clone()).or_default(), v);
                }
                first.dnp |= u.dnp;
                first.unclear = first.unclear.take().or(u.unclear);
                first.excluded |= u.excluded;
                first.off_board |= u.off_board;
            }
            for _ in 0..times {
                parts.push(first.clone());
            }
        }
    }
    let mut lines: BTreeMap<[String; 6], Vec<Placed>> = BTreeMap::new();
    let (mut no_footprint, mut no_value, mut off) = (vec![], vec![], vec![]);
    // By what a field DNP says, the parts in the BOM whose field says neither yes nor no.
    let mut unclear: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for p in parts {
        if p.excluded {
            made.excluded.push(p.reference);
            continue;
        }
        if p.dnp {
            made.dnp.push(p.reference);
            continue;
        }
        if let Some(says) = &p.unclear {
            unclear.entry(says.clone()).or_default().push(p.reference.clone());
        }
        if p.footprint.is_empty() {
            no_footprint.push(p.reference.clone());
        }
        if matches!(p.value.as_str(), "" | "~") {
            no_value.push(p.reference.clone());
        }
        if p.off_board {
            off.push(p.reference.clone());
        }
        lines.entry([p.value.clone(), p.footprint.clone(), p.manufacturer.clone(), p.part_number.clone(), p.lcsc.clone(), p.other_numbers.clone()]).or_default().push(p);
    }
    for ([value, footprint, manufacturer, part_number, lcsc, other_numbers], mut ps) in lines {
        ps.sort_by_key(|p| order(&p.reference));
        // A field that is not the same for all parts of one line: they were put together by what is above, this one may
        // matter too, such as a voltage or a tolerance, and the file does not carry it.
        let names: BTreeSet<&String> = ps.iter().flat_map(|p| p.fields.keys()).collect();
        for n in names {
            // Many parts name no datasheet, and that is no other datasheet.
            let sheet = n.eq_ignore_ascii_case("datasheet");
            let says: BTreeSet<&str> = ps.iter().filter(|p| !sheet || p.fields.contains_key(n)).map(|p| p.fields.get(n).map_or("", String::as_str)).collect();
            if says.len() > 1 {
                let who = ps.iter().filter(|p| !sheet || p.fields.contains_key(n)).map(|p| format!("{} {}", p.reference, p.fields.get(n).map_or("(none)", String::as_str))).take(6).collect::<Vec<_>>().join(", ");
                made.not_checked.push(format!("On the line {} {}, the field {n} is not the same for all, and the BOM does not carry it: {who}{}", if value.is_empty() { "(no value)" } else { &value }, footprint, if ps.len() > 6 { ", ..." } else { "" }));
            }
        }
        let rated: Vec<String> = ps.iter().map(|p| rating(&p.fields)).collect();
        made.ratings.extend(ps.iter().zip(&rated).filter(|(_, r)| !r.is_empty()).map(|(p, r)| (p.reference.clone(), r.clone())));
        let rated_voltage = rated.first().filter(|r| rated.iter().all(|x| x == *r)).cloned().unwrap_or_default();
        made.lines.push(Line { references: ps.into_iter().map(|p| p.reference).collect(), value, footprint, manufacturer, part_number, lcsc, other_numbers, rated_voltage });
    }
    made.lines.sort_by(|a, b| order(&a.references[0]).cmp(&order(&b.references[0])));
    // The same value written two ways, on two lines that are otherwise the same: "100nF" and "0.1uF". The lines of one
    // footprint and part number are sorted by their number, so that only neighbours are held together.
    let mut alike: BTreeMap<[&str; 5], Vec<(f64, usize)>> = BTreeMap::new();
    for (i, l) in made.lines.iter().enumerate() {
        if let Some(x) = quarter_board::value::parse_eng(&l.value).filter(|x| x.is_finite()) {
            alike.entry([&l.footprint, &l.manufacturer, &l.part_number, &l.lcsc, &l.other_numbers].map(String::as_str)).or_default().push((x, i));
        }
    }
    let mut twice = vec![];
    for mut g in alike.into_values() {
        g.sort_by(|a, b| a.0.total_cmp(&b.0));
        for j in 0..g.len() {
            for m in j + 1..g.len() {
                if g[m].0 - g[j].0 > 1e-9 * g[m].0.abs().max(g[j].0.abs()) {
                    break;
                }
                let (a, b) = (&made.lines[g[j].1], &made.lines[g[m].1]);
                if a.value != b.value && quarter_board::value::same_value(&a.value, &b.value) {
                    twice.push(format!("{} and {} are the same value written two ways, so they are on two lines: {} and {}", a.references[0], b.references[0], a.value, b.value));
                }
            }
        }
    }
    made.notes.extend(twice);
    made.unnumbered = unnumbered.len();
    if !unnumbered.is_empty() {
        made.not_checked.push(format!("No reference yet, so each symbol is counted as one part, and a chip drawn as several units is counted more than once: {}. Run voltage annotate first", unnumbered.join(", ")));
    }
    if !no_footprint.is_empty() {
        made.not_checked.push(format!("No footprint: {}. They are in the BOM, but their line does not say which part to buy or place", listed(&no_footprint)));
    }
    if !no_value.is_empty() {
        made.not_checked.push(format!("No value: {}. They are in the BOM with an empty value", listed(&no_value)));
    }
    if !forms.is_empty() {
        made.not_checked.push(format!("The units of one part name different footprints, and the first was taken: {}", forms.into_iter().collect::<Vec<_>>().join(", ")));
    }
    if !odd.is_empty() {
        made.not_checked.push(format!("The units of one part do not say the same, and the first was taken: {}", odd.into_iter().collect::<Vec<_>>().join(", ")));
    }
    if !halves.is_empty() {
        made.not_checked.push(format!("The units of one part are not marked the same, so the whole part was left out: {}", halves.join(", ")));
    }
    for (says, refs) in unclear {
        made.not_checked.push(format!("A field DNP says \"{says}\", which does not clearly say do not fit, so these are in the BOM: {}", listed(&refs)));
    }
    if !off.is_empty() {
        made.notes.push(format!("Not on the board, and in the BOM as KiCad has it: {}", listed(&off)));
    }
    if made.lines.is_empty() {
        made.not_checked.push("The schematic has no part for a BOM".into());
    }
    for v in [&mut made.dnp, &mut made.excluded, &mut made.aids] {
        v.sort_by_key(|n| order(n));
    }
}

/// References in their order, R2 before R10.
fn listed(v: &[String]) -> String {
    let mut v = v.to_vec();
    v.sort_by_key(|n| order(n));
    v.join(", ")
}

/// A schematic file, or a project by its folder or its .kicad_pro.
pub fn file(path: &Path) -> Result<Made, String> {
    if !path.exists() {
        return Err(format!("{} was not opened: there is no such file", path.display()));
    }
    let root: PathBuf = crate::board_check::find(path)?.sch.ok_or_else(|| format!("{} has no schematic (.kicad_sch) beside it", path.display()))?;
    let bytes = quarter_report::read_file(&root, crate::csv::LARGEST_CAPTURE).map_err(|e| format!("{} was not opened: {e}", root.display()))?;
    let name = root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let dir = root.parent().map(Path::to_path_buf).unwrap_or_default();
    let open = crate::work::beside(&dir);
    let made = make(&name, &String::from_utf8_lossy(&bytes), &open);
    made
}

fn many(n: usize, what: &str) -> String {
    if n == 1 { format!("1 {what}") } else { format!("{n} {what}s") }
}

/// A text that a spreadsheet would run as a formula gets a mark before it, as the reports of Quarter do it.
fn mark(s: &str) -> String {
    if s.starts_with(['=', '+', '-', '@', '\t', '\r']) { format!("'{s}") } else { s.to_string() }
}

fn cell(s: &str) -> String {
    let s = mark(s);
    if s.contains([',', '"', '\n', '\r']) { format!("\"{}\"", s.replace('"', "\"\"")) } else { s }
}

pub const HEAD: [&str; 6] = ["Qty", "References", "Value", "Footprint", "Manufacturer", "MPN"];

impl Made {
    pub fn parts(&self) -> usize {
        self.lines.iter().map(Line::quantity).sum()
    }

    /// 0 fine, 3 something is wrong, 5 something not checked.
    pub fn exit_code(&self) -> i32 {
        if !self.wrong.is_empty() { 3 } else if !self.not_checked.is_empty() { 5 } else { 0 }
    }

    /// What stands first where the BOM must not be taken for the parts of the design.
    pub fn broken(&self) -> Option<&'static str> {
        if !self.wrong.is_empty() {
            Some("Wrong: two parts have one reference")
        } else if self.incomplete {
            Some("Not whole: a sheet was not read")
        } else if self.unnumbered > 0 {
            Some("Not sure: some parts have no reference yet, so the quantities may be wrong")
        } else {
            None
        }
    }

    /// The same, and also when only something was not checked.
    pub fn status(&self) -> Option<&'static str> {
        self.broken().or_else(|| (!self.not_checked.is_empty()).then_some("Not all was checked: see Not checked"))
    }

    pub fn headline(&self) -> String {
        format!("{}: {} on {}, from {} on {}", self.name, many(self.parts(), "part"), many(self.lines.len(), "line"), many(self.symbols, "symbol"), many(self.sheets.len(), "sheet"))
    }

    /// Which of the columns that not every design has are there: LCSC, other part numbers, and the rated voltage.
    fn more(&self) -> [bool; 3] {
        let any = |of: fn(&Line) -> &String| self.lines.iter().any(|l| !of(l).is_empty());
        [any(|l| &l.lcsc), any(|l| &l.other_numbers), any(|l| &l.rated_voltage)]
    }

    fn head(&self) -> Vec<&'static str> {
        let [lcsc, other, rated] = self.more();
        HEAD.into_iter().chain(lcsc.then_some("LCSC")).chain(other.then_some("Other part numbers")).chain(rated.then_some("Rated voltage")).collect()
    }

    /// The cells of a line, in the order of [`Made::head`], with the references put together by `between`.
    fn cells(&self, l: &Line, between: &str) -> Vec<String> {
        let [lcsc, other, rated] = self.more();
        let mut out = vec![l.quantity().to_string(), l.references.join(between), l.value.clone(), l.footprint.clone(), l.manufacturer.clone(), l.part_number.clone()];
        out.extend(lcsc.then(|| l.lcsc.clone()));
        out.extend(other.then(|| l.other_numbers.clone()));
        out.extend(rated.then(|| l.rated_voltage.clone()));
        out
    }

    /// The lines as Voltage's own BOM reader reads them, the header first.
    pub fn rows(&self) -> Vec<Vec<String>> {
        let mut out = vec![self.head().into_iter().map(String::from).collect::<Vec<_>>()];
        out.extend(self.lines.iter().map(|l| self.cells(l, ",")));
        out
    }

    /// The CSV file.
    pub fn csv(&self) -> String {
        self.rows().iter().map(|r| r.iter().map(|c| cell(c)).collect::<Vec<_>>().join(",") + "\n").collect()
    }

    /// The lines that are left out, in words.
    pub fn left_out(&self) -> Vec<String> {
        let mut out = vec![];
        if !self.power.is_empty() {
            let kinds: BTreeSet<String> = self.power.iter().map(|r| r.chars().take_while(|c| !c.is_ascii_digit()).collect()).collect();
            out.push(format!("{}, which are no parts ({})", many(self.power.len(), "power symbol"), kinds.into_iter().collect::<Vec<_>>().join(", ")));
        }
        if !self.aids.is_empty() {
            out.push(format!("{} with a reference that begins with #, such as a logo: {}", many(self.aids.len(), "symbol"), self.aids.join(", ")));
        }
        if !self.dnp.is_empty() {
            out.push(format!("{} marked do not fit (DNP): {}", many(self.dnp.len(), "part"), self.dnp.join(", ")));
        }
        if !self.excluded.is_empty() {
            out.push(format!("{} marked to be left out of the BOM: {}", many(self.excluded.len(), "part"), self.excluded.join(", ")));
        }
        out
    }

    /// The BOM as text to copy: the lines split by tabs, so that a spreadsheet takes them as columns, and then what is
    /// left out and what is not checked.
    pub fn text(&self) -> String {
        let broken = self.broken().map_or(String::new(), |s| format!(" {s}."));
        let mut o = format!("{}.{broken}\n{}\n", self.headline(), self.head().join("\t"));
        for l in &self.lines {
            _ = writeln!(o, "{}", self.cells(l, ", ").join("\t"));
        }
        for l in self.left_out() {
            _ = writeln!(o, "Left out: {l}.");
        }
        for w in &self.wrong {
            _ = writeln!(o, "[FAIL]        Two parts with one reference: {w}.");
        }
        for n in &self.not_checked {
            _ = writeln!(o, "[not checked] {n}.");
        }
        for n in &self.notes {
            _ = writeln!(o, "Note: {n}.");
        }
        o
    }

    pub fn json(&self) -> serde_json::Value {
        let lines: Vec<_> = self.lines.iter().map(|l| json!({"quantity": l.quantity(), "references": l.references, "value": l.value, "footprint": l.footprint, "manufacturer": l.manufacturer, "part_number": l.part_number, "lcsc": l.lcsc, "other_part_numbers": l.other_numbers, "rated_voltage": l.rated_voltage})).collect();
        json!({"schematic": self.name, "sheets": self.sheets, "symbols": self.symbols, "parts": self.parts(), "lines": lines, "left_out": {"power_symbols": self.power.len(), "other_hash_symbols": self.aids, "dnp": self.dnp, "excluded_from_bom": self.excluded}, "wrong": self.wrong, "not_checked": self.not_checked, "notes": self.notes, "exit_code": self.exit_code()})
    }

    /// The BOM read back by Voltage's own reader, from these rows: each line must come back with its references, quantity,
    /// value, footprint, maker and part numbers. `marked` is for a CSV file, where a formula gets its mark.
    pub fn read_back(&self, rows: &[Vec<String>], marked: bool) -> Result<crate::bom::Bom, String> {
        let back = crate::bom::read(rows).map_err(|e| e.message)?;
        let m = |s: &str| if marked { mark(s) } else { s.to_string() };
        if back.lines.len() != self.lines.len() {
            return Err(format!("it reads back as {} lines, not {}", back.lines.len(), self.lines.len()));
        }
        for (a, b) in self.lines.iter().zip(&back.lines) {
            let refs: Vec<String> = a.references.iter().map(|r| m(r)).collect();
            let cells = [(&a.value, &b.value), (&a.footprint, &b.footprint), (&a.manufacturer, &b.manufacturer), (&a.part_number, &b.part_number), (&a.lcsc, &b.lcsc), (&a.other_numbers, &b.other_numbers), (&a.rated_voltage, &b.rated_voltage)];
            let same = b.designators == refs && b.quantity == a.quantity() as f64 && cells.iter().all(|(mine, read)| **read == m(mine).trim());
            if !same {
                return Err(format!("the line of {} reads back as another one. A reference, a value or a footprint holds a sign that a BOM file cannot hold", a.references.first().map_or("", String::as_str)));
            }
        }
        Ok(back)
    }

    /// Writes the CSV file, and reads it back. Nothing is written when the BOM would be wrong or would miss parts.
    pub fn write(&self, to: &Path, force: bool) -> Result<(), String> {
        if !self.wrong.is_empty() {
            return Err("Nothing was written: two parts have one reference, so the BOM would be wrong".into());
        }
        if self.incomplete {
            return Err("Nothing was written: a sheet was not read, so the BOM would miss its parts".into());
        }
        if self.unnumbered > 0 {
            return Err("Nothing was written: some parts have no reference yet, so the quantities may be wrong. Run voltage annotate first".into());
        }
        let text = self.csv();
        self.read_back(&crate::csv::read_text(&text), true).map_err(|e| format!("Nothing was written: {e}"))?;
        let mut open = std::fs::OpenOptions::new();
        if force { open.write(true).create(true).truncate(true) } else { open.write(true).create_new(true) };
        open.open(to).and_then(|mut f| std::io::Write::write_all(&mut f, text.as_bytes())).map_err(|e| {
            let why = if e.kind() == std::io::ErrorKind::AlreadyExists { "it is there already. Use --force to replace it, or name another file".to_string() } else { e.to_string() };
            format!("{} was not written: {why}", to.display())
        })?;
        let again = quarter_report::read_file(to, crate::csv::LARGEST_CAPTURE).map_err(|e| e.to_string())?;
        self.read_back(&crate::csv::read_text(&String::from_utf8_lossy(&again)), true).map_err(|e| format!("{} was written, but it does not read back as the schematic: {e}. Do not use it", to.display()))?;
        Ok(())
    }
}

/// The exit code of two things together: 3, something is wrong, before 2, could not run, before 5, not checked.
fn worse(a: i32, b: i32) -> i32 {
    let rank = |c: i32| [0, 5, 2, 3].iter().position(|x| *x == c);
    if rank(a) >= rank(b) { a } else { b }
}

/// The BOM for a compare, where a line whose parts do not have one rated voltage is a line for each of them.
fn by_rating(made: &Made, mut bom: crate::bom::Bom) -> crate::bom::Bom {
    let mut lines = vec![];
    for l in bom.lines {
        let mut by: BTreeMap<&str, Vec<String>> = BTreeMap::new();
        for d in &l.designators {
            by.entry(made.ratings.get(d).map_or("", String::as_str)).or_default().push(d.clone());
        }
        lines.extend(by.into_iter().map(|(rated, designators)| crate::bom::Line { quantity: designators.len() as f64, designators, rated_voltage: rated.to_string(), ..l.clone() }));
    }
    bom.lines = lines;
    bom
}

/// Holds the BOM against another one, and says it into `out`. The exit code of that alone, and it as JSON.
fn against(made: &Made, o: &Path, out: &mut String) -> Result<(i32, serde_json::Value), String> {
    let mine = made.read_back(&made.rows(), false).map_err(|e| format!("The BOM of the schematic could not be compared: {e}"))?;
    let mine = by_rating(made, mine);
    let theirs = crate::bom::read(&crate::csv::read_file(o)?).map_err(|e| format!("{}: {}", o.display(), e.message))?;
    let d = crate::bom::compare(&mine, &theirs, None).map_err(|e| format!("{} could not be compared: {}", o.display(), e.message.replace("file a ", "the schematic ").replace("file b ", "that file ")))?;
    _ = writeln!(out, "Compared with {} by {}: {} the same, {} added, {} removed, {} changed.", o.display(), if d.key == crate::bom::BomKey::Designator { "reference" } else { "part number" }, d.unchanged, d.added.len(), d.removed.len(), d.changes.len() + d.quantity_changes.len());
    for p in &d.added {
        _ = writeln!(out, "  only in {}: {} {} {}", o.display(), p.key, p.value, p.footprint);
    }
    for p in &d.removed {
        _ = writeln!(out, "  only in the schematic: {} {} {}", p.key, p.value, p.footprint);
    }
    for c in &d.changes {
        _ = writeln!(out, "  {} {}: {} in the schematic, {} in {}", c.key, c.kind.column(), c.a, c.b, o.display());
    }
    for q in &d.quantity_changes {
        _ = writeln!(out, "  quantity of {}: {} in the schematic, {} in {}", q.part, q.a, q.b, o.display());
    }
    for n in &d.not_checked {
        _ = writeln!(out, "[not checked] {}.", n.replace("File a,", "The schematic,").replace("File b,", &format!("{},", o.display())).replace("file a ", "the schematic ").replace("file b ", &format!("{} ", o.display())).trim_end_matches('.'));
    }
    let code = if d.has_differences() { 3 } else if d.not_checked.is_empty() { 0 } else { 5 };
    Ok((code, json!({"with": o.display().to_string(), "same": d.unchanged, "added": d.added.len(), "removed": d.removed.len(), "changed": d.changes.len() + d.quantity_changes.len(), "not_checked": d.not_checked})))
}

pub fn cli(args: impl Iterator<Item = String>) -> i32 {
    crate::cmd::code(run(args))
}

fn run(mut args: impl Iterator<Item = String>) -> Result<i32, String> {
    let file_name = args.next().filter(|a| !a.starts_with("--")).ok_or(USAGE)?;
    let (mut to, mut other, mut force, mut json) = (None, None, false, false);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--to" => to = Some(PathBuf::from(crate::cmd::next(&a, &mut args)?)),
            "--compare" => other = Some(PathBuf::from(crate::cmd::next(&a, &mut args)?)),
            "--force" => force = true,
            "--json" => json = true,
            _ => return Err(USAGE.into()),
        }
    }
    if let Some(t) = to.as_ref().filter(|t| !t.extension().is_some_and(|e| e.eq_ignore_ascii_case("csv"))) {
        return Err(format!("{} does not end with .csv", t.display()));
    }
    let made = file(Path::new(&file_name))?;
    let mut out = made.text();
    let mut code = made.exit_code();
    let (mut written, mut write_error) = (None, None);
    if let Some(t) = &to {
        match made.write(t, force) {
            Ok(()) => {
                _ = writeln!(out, "Written: {}. Read back from the file: {} with {}, as above.", t.display(), many(made.lines.len(), "line"), many(made.parts(), "part"));
                written = Some(t.display().to_string());
            }
            Err(e) => {
                _ = writeln!(out, "{}.", e.trim_end_matches('.'));
                (code, write_error) = (worse(code, 5), Some(e));
            }
        }
    }
    let (mut compared, mut compare_error) = (serde_json::Value::Null, None);
    if let Some(o) = &other {
        if made.unnumbered > 0 {
            _ = writeln!(out, "Not compared with {}: some parts have no reference yet. Run voltage annotate first.", o.display());
            code = worse(code, 5);
        } else {
            // A failure here must not hide what was said and written above.
            match against(&made, o, &mut out) {
                Ok((found, value)) => (code, compared) = (worse(code, found), value),
                Err(e) => {
                    _ = writeln!(out, "{}.", e.trim_end_matches('.'));
                    (code, compare_error) = (worse(code, 2), Some(e));
                }
            }
        }
    }
    if json {
        let mut j = made.json();
        j["written"] = json!(written);
        j["write_error"] = json!(write_error);
        j["compared"] = compared;
        j["compare_error"] = json!(compare_error);
        j["exit_code"] = json!(code);
        println!("{j:#}");
    } else {
        print!("{out}");
    }
    Ok(code)
}
