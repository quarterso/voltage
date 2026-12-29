//! Numbers the parts of a drawing, as KiCad's annotate does: R? becomes R7.
//!
//! - The prefix stays what the symbol has: R, C, U.
//! - By default only parts without a number (R?) are filled. A part that has a number keeps it. `all` numbers every part
//!   from 1 again.
//! - The order is sheet by sheet (the first file, then the sheets it shows, in the order they stand there), and on a sheet
//!   from the top down, a row at a time, and left to right inside a row.
//! - A new number is the highest in use for its prefix plus one. A gap that a deleted part left stays a gap, so a number is
//!   never given a second time.
//! - The pieces of one chip (U1A, U1B) keep one number. Unnumbered pieces of the same symbol join one number as long as
//!   each piece is a unit that the number does not have yet.
//! - Two parts with one reference that are not pieces of one chip, or one reference on two different symbols, are FAIL.
//!   Nothing is changed then, except with `all`, which gives every part a new number and so ends the clash.

use std::collections::{BTreeMap, BTreeSet};

use crate::Doc;
use crate::look::{Kind, things};
use crate::node::{mm, parse};

/// One part, as it stands.
#[derive(Debug, Clone)]
pub struct Part {
    pub sheet: usize,
    pub id: String,
    pub name: String,
    pub symbol: String,
    pub unit: i64,
    pub at: (i64, i64),
}

/// One new reference.
#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    pub sheet: usize,
    pub id: String,
    pub from: String,
    pub to: String,
    pub at: (i64, i64),
}

#[derive(Debug, Default)]
pub struct Plan {
    pub changes: Vec<Change>,
    /// Duplicates and clashes, each said with the references and where they stand.
    pub fails: Vec<String>,
}

fn letters(name: &str) -> &str {
    name.trim_end_matches(|c: char| c.is_ascii_digit() || c == '?')
}

/// The prefix of a reference that can be numbered, and its number if it has one.
fn split(name: &str) -> Option<(&str, Option<u64>)> {
    let p = letters(name);
    if p.is_empty() || !p.chars().all(|c| c.is_ascii_alphabetic() || c == '_') {
        return None;
    }
    let rest = &name[p.len()..];
    match rest {
        "" | "?" => Some((p, None)),
        n if n.chars().all(|c| c.is_ascii_digit()) => n.parse().ok().map(|n| (p, Some(n))),
        _ => None,
    }
}

/// The parts of the sheets, in the order in which they are numbered: sheet, then top to bottom, then left to right.
pub fn parts(docs: &[Doc]) -> Vec<Part> {
    let mut all = vec![];
    for (sheet, d) in docs.iter().enumerate() {
        let root = d.root();
        for t in things(&root).into_iter().filter(|t| t.kind == Kind::Part) {
            let unit = Doc::thing(&root, &t.id).and_then(|n| n.one("unit")).and_then(|u| u.at(1).parse().ok()).unwrap_or(1);
            all.push(Part { sheet, id: t.id, name: t.name, symbol: t.symbol, unit, at: t.at });
        }
    }
    all.sort_by_key(|p| (p.sheet, p.at.1, p.at.0));
    all
}

struct Group {
    prefix: String,
    number: Option<u64>,
    symbol: String,
    units: BTreeSet<i64>,
    members: Vec<usize>,
}

fn place(p: &Part, sheets: &[String]) -> String {
    format!("{} at {},{}", sheets.get(p.sheet).map_or("?", |s| s.as_str()), mm(p.at.0), mm(p.at.1))
}

/// What to change. `sheets` are the names of the files, to say where a part stands.
pub fn plan(docs: &[Doc], sheets: &[String], all: bool) -> Plan {
    let list = parts(docs);
    let mut out = Plan::default();
    let mut groups: Vec<Group> = vec![];
    let mut by_name: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    let mut open: BTreeMap<(String, String), Vec<usize>> = BTreeMap::new();
    let mut seen_fail: BTreeSet<&str> = BTreeSet::new();
    for (i, p) in list.iter().enumerate() {
        let Some((prefix, number)) = split(&p.name) else { continue };
        let new = |groups: &mut Vec<Group>| {
            groups.push(Group { prefix: prefix.into(), number, symbol: p.symbol.clone(), units: BTreeSet::from([p.unit]), members: vec![i] });
            groups.len() - 1
        };
        match number {
            Some(_) => {
                let there = by_name.get(p.name.as_str()).cloned().unwrap_or_default();
                let fits = there.iter().copied().find(|&g| groups[g].symbol == p.symbol && !groups[g].units.contains(&p.unit));
                if let Some(g) = fits {
                    groups[g].units.insert(p.unit);
                    groups[g].members.push(i);
                } else {
                    if !there.is_empty() && !all && seen_fail.insert(p.name.as_str()) {
                        let at: Vec<String> = list.iter().filter(|q| q.name == p.name).map(|q| format!("{} {} unit {} ({})", q.name, q.symbol, q.unit, place(q, sheets))).collect();
                        let why = if there.iter().all(|&g| groups[g].symbol == p.symbol) { "is used by more than one part" } else { "is on different symbols" };
                        out.fails.push(format!("FAIL {} {why}: {}", p.name, at.join("; ")));
                    }
                    let g = new(&mut groups);
                    by_name.entry(p.name.as_str()).or_default().push(g);
                }
            }
            None => {
                let key = (prefix.to_string(), p.symbol.clone());
                let there = open.get(&key).cloned().unwrap_or_default();
                if let Some(g) = there.iter().copied().find(|&g| !groups[g].units.contains(&p.unit)) {
                    groups[g].units.insert(p.unit);
                    groups[g].members.push(i);
                } else {
                    let g = new(&mut groups);
                    open.entry(key).or_default().push(g);
                }
            }
        }
    }
    // A numbered part and the numbers in use: the highest of each prefix.
    let mut top: BTreeMap<String, u64> = BTreeMap::new();
    for g in &groups {
        if let Some(n) = g.number {
            let t = top.entry(g.prefix.clone()).or_default();
            *t = (*t).max(n);
        }
    }
    let mut order: Vec<usize> = (0..groups.len()).collect();
    order.sort_by_key(|&g| groups[g].members[0]);
    let mut count: BTreeMap<String, u64> = BTreeMap::new();
    for g in order {
        let grp = &groups[g];
        let n = if all {
            count.entry(grp.prefix.clone()).or_default()
        } else if grp.number.is_none() {
            top.entry(grp.prefix.clone()).or_default()
        } else {
            continue;
        };
        // The next number after the highest in use. A reference taken from the file can be the largest number there is;
        // then there is no next one, and wrapping to 0 or a panic would be wrong.
        let Some(next) = n.checked_add(1) else {
            let p = &list[grp.members[0]];
            out.fails.push(format!("FAIL {} ({}): {}{} is the highest number that can be, so there is no next number for it", p.name, place(p, sheets), grp.prefix, n));
            continue;
        };
        *n = next;
        let to = next;
        let to = format!("{}{to}", grp.prefix);
        for &m in &grp.members {
            let p = &list[m];
            if p.name != to {
                out.changes.push(Change { sheet: p.sheet, id: p.id.clone(), from: p.name.clone(), to: to.clone(), at: p.at });
            }
        }
    }
    out.changes.sort_by_key(|c| (c.sheet, c.at.1, c.at.0));
    out
}

/// Does the changes: one step for each sheet, so that undo in the window takes a sheet back whole.
pub fn apply(docs: &mut [Doc], plan: &Plan) -> Result<(), String> {
    for (k, d) in docs.iter_mut().enumerate() {
        let new: Vec<(String, String)> = plan.changes.iter().filter(|c| c.sheet == k).map(|c| (c.id.clone(), c.to.clone())).collect();
        if !new.is_empty() {
            d.number_parts("annotate", &new)?;
        }
    }
    Ok(())
}

/// The files of a project: the first, and the sheets that it shows, and those that they show, each once, as names beside
/// the first one. `open` gives the text of a name.
pub fn project(first: &str, open: &dyn Fn(&str) -> Option<String>) -> Result<(Vec<String>, Vec<Doc>), String> {
    project_uses(first, open).map(|(names, docs, _)| (names, docs))
}

/// As `project`, with how many times each file is shown as a sheet (the first file: 1). A file shown twice is one file
/// with two sets of parts in KiCad, each with its own references; a number written into the file would be one number
/// for both, so such a sheet must not be numbered here.
pub fn project_uses(first: &str, open: &dyn Fn(&str) -> Option<String>) -> Result<(Vec<String>, Vec<Doc>, Vec<usize>), String> {
    let mut uses = vec![1usize];
    let mut names = vec![String::new()];
    let mut docs = vec![Doc::read(first.as_bytes())?];
    let mut k = 0;
    while k < docs.len() {
        let folder = names[k].rsplit_once('/').map_or(String::new(), |f| f.0.to_string());
        let text = docs[k].text().to_string();
        let root = parse(&text)?;
        for s in root.all("sheet") {
            let f = s.field(&["Sheetfile", "Sheet file"]);
            if f.is_empty() {
                continue;
            }
            let name = if folder.is_empty() { f } else { format!("{folder}/{f}") };
            if let Some(at) = names.iter().position(|n| *n == name) {
                uses[at] += 1;
                continue;
            }
            let t = open(&name).ok_or_else(|| format!("its sheet {name} is not there"))?;
            docs.push(Doc::read(t.as_bytes()).map_err(|e| format!("the sheet {name}: {e}"))?);
            names.push(name);
            uses.push(1);
            if names.len() > 500 {
                return Err("it has more than 500 sheets".into());
            }
        }
        k += 1;
    }
    Ok((names, docs, uses))
}
