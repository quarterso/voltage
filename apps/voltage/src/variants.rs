//! `voltage variants BOM.csv VARIANTS.csv [--variant NAME]` (row 44): assembly variants, fit and do not fit, from one BOM.
//!
//! VARIANTS.csv: Reference, then one column for each variant. A cell says `fit` or `dnf` (also `dnp`, `no fit`). Only parts that
//! differ need a row; every other part of the BOM is fitted in every variant. A reference that the BOM does not have is refused.
//! A part that the BOM's own DNP column marks is fitted in no variant, unless the row of VARIANTS.csv says `fit`.

use std::collections::BTreeSet;

use serde_json::json;

pub const USAGE: &str = "usage: voltage variants BOM.csv VARIANTS.csv [--variant NAME] [--json]\n         assembly variants. VARIANTS.csv: Reference,<variant>,<variant>... with fit or dnf in each cell; parts without a row are fitted in all. Without --variant each variant is counted and its parts not fitted are named; with it, the BOM of that variant is written out as CSV. Exit codes: 0 fine, 2 could not run, 5 something in the BOM is not sure";

pub fn cli(args: impl Iterator<Item = String>) -> i32 {
    crate::cmd::code(run(args))
}

fn quoted(s: &str) -> String {
    // A spreadsheet runs a cell that begins like a formula.
    let s = if s.starts_with(['=', '+', '-', '@', '\t', '\r']) { format!("'{s}") } else { s.to_string() };
    if s.contains([',', ';', '\t', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s
    }
}

fn run(mut args: impl Iterator<Item = String>) -> Result<i32, String> {
    let (mut files, mut want, mut as_json) = (vec![], None, false);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--json" => as_json = true,
            "--variant" => want = Some(crate::cmd::next(&a, &mut args)?),
            x if x.starts_with("--") => return Err(USAGE.into()),
            _ => files.push(a),
        }
    }
    let [bom_file, table_file] = files.as_slice() else { return Err(USAGE.into()) };
    let read = |p: &str| quarter_report::read_text(p, crate::csv::LARGEST_CAPTURE).map_err(|e| format!("{p} was not opened: {e}"));
    let (bom_text, table_text) = (read(bom_file)?, read(table_file)?);
    let mut bom_rows = crate::csv::read_text(&bom_text);
    let read_bom = |rows: &[Vec<String>]| crate::bom::read(rows).map_err(|e| format!("{bom_file}: {}", e.message));
    let mut bom = read_bom(&bom_rows)?;
    // The BOM's own column of parts that are not fitted. It is taken out before the BOM is read again, so that it is not
    // told as a column that nobody looked at.
    let mut marked: BTreeSet<String> = BTreeSet::new();
    let mut unfitted_rows: BTreeSet<usize> = BTreeSet::new();
    let dnp: Vec<usize> = bom.header.iter().enumerate().filter(|(_, h)| ["dnp", "dnf", "donotpopulate", "donotplace", "donotfit", "donotmount", "nofit"].contains(&h.to_lowercase().replace(|c: char| !c.is_alphanumeric(), "").as_str())).map(|(i, _)| i).collect();
    if !dnp.is_empty() {
        for l in &bom.lines {
            for at in &dnp {
                let cell = bom_rows.get(l.row - 1).and_then(|r| r.get(*at)).map_or(String::new(), |c| c.trim().to_lowercase());
                match cell.as_str() {
                    "" | "no" | "n" | "false" | "0" | "fit" | "fitted" => {}
                    "yes" | "y" | "true" | "1" | "x" | "dnp" | "dnf" | "do not populate" | "do not place" | "do not fit" | "no fit" => {
                        marked.extend(l.designators.iter().cloned());
                        unfitted_rows.insert(l.row);
                    }
                    other => return Err(format!("{bom_file}: row {}: \"{other}\" in the column {} is neither yes nor no, so no variant is written", l.row, bom.header[*at])),
                }
            }
        }
        for r in &mut bom_rows {
            for at in &dnp {
                if let Some(c) = r.get_mut(*at) {
                    c.clear();
                }
            }
        }
        bom = read_bom(&bom_rows)?;
    }
    let rows = crate::csv::read_text(&table_text);
    if !table_text.ends_with('\n') {
        return Err(format!("{table_file} has no line end at its end and may be cut"));
    }
    let mut all = BTreeSet::new();
    let mut doubts: Vec<String> = bom.notes.clone();
    doubts.extend(bom.unread.iter().cloned());
    for l in &bom.lines {
        if l.designators.is_empty() {
            doubts.push(format!("row {} of the BOM has no reference, so no variant can leave it out", l.row));
        }
        for d in &l.designators {
            if !all.insert(d.clone()) {
                return Err(format!("{bom_file}: {d} stands twice"));
            }
        }
    }
    if !bom_text.ends_with('\n') {
        doubts.push("the BOM has no line end at its end and may be cut".into());
    }
    let head: Vec<String> = rows.first().map(|r| r.iter().map(|c| c.trim().to_string()).collect()).unwrap_or_default();
    if head.len() < 2 || !head[0].eq_ignore_ascii_case("reference") {
        return Err(format!("{table_file}: the heading is Reference and then a column for each variant"));
    }
    let names = &head[1..];
    for (k, n) in names.iter().enumerate() {
        if n.is_empty() || names[..k].contains(n) {
            return Err(format!("{table_file}: a variant without a name, or a name twice"));
        }
    }
    let mut out: Vec<BTreeSet<String>> = vec![marked; names.len()];
    let mut seen = BTreeSet::new();
    for (i, r) in rows.iter().enumerate().skip(1) {
        if r.len() != head.len() {
            return Err(format!("{table_file}: row {} has another number of cells than the heading", i + 1));
        }
        let refs = crate::bom::expand_designators(&r[0]);
        if refs.is_empty() {
            return Err(format!("{table_file}: row {} names no reference", i + 1));
        }
        for d in &refs {
            if !all.contains(d) {
                return Err(format!("{table_file}: {d} is not in the BOM"));
            }
            if !seen.insert(d.clone()) {
                return Err(format!("{table_file}: {d} has two rows"));
            }
        }
        for (v, cell) in r[1..].iter().enumerate() {
            match cell.trim().to_lowercase().as_str() {
                "fit" => out[v].retain(|d| !refs.contains(d)),
                "dnf" | "dnp" | "no fit" => out[v].extend(refs.iter().cloned()),
                c => return Err(format!("{table_file}: row {}: \"{c}\" is neither fit nor dnf", i + 1)),
            }
        }
    }
    let code = if doubts.is_empty() { 0 } else { 5 };
    if let Some(w) = want {
        let v = names.iter().position(|n| *n == w).ok_or_else(|| format!("there is no variant \"{w}\"; there are: {}", names.join(", ")))?;
        let rated = bom.lines.iter().any(|l| !l.rated_voltage.is_empty());
        println!("Reference,Qty,Value,Footprint,Manufacturer,MPN,LCSC,Other part numbers{}", if rated { ",Rated voltage" } else { "" });
        for l in &bom.lines {
            let fitted: Vec<String> = l.designators.iter().filter(|d| !out[v].contains(*d)).cloned().collect();
            if l.designators.is_empty() && !unfitted_rows.contains(&l.row) || !fitted.is_empty() {
                let qty = if l.designators.is_empty() { l.quantity.to_string() } else { fitted.len().to_string() };
                let cells = [fitted.join(" "), qty, l.value.clone(), l.footprint.clone(), l.manufacturer.clone(), l.part_number.clone(), l.lcsc.clone(), l.other_numbers.clone()];
                println!("{}", cells.iter().chain(rated.then_some(&l.rated_voltage)).map(|c| quoted(c)).collect::<Vec<_>>().join(","));
            }
        }
        for d in &doubts {
            eprintln!("Not checked: {d}.");
        }
        return Ok(code);
    }
    let list: Vec<_> = names.iter().zip(&out).map(|(n, o)| (n.clone(), all.len() - o.len(), o.iter().cloned().collect::<Vec<_>>())).collect();
    if as_json {
        let v: Vec<_> = list.iter().map(|(n, f, o)| json!({"variant": n, "fitted": f, "not_fitted": o})).collect();
        println!("{:#}", json!({"variants": v, "doubts": doubts, "exit_code": code}));
    } else {
        for (n, f, o) in &list {
            println!("{n}: {f} fitted, {} not fitted{}{}", o.len(), if o.is_empty() { "" } else { ": " }, o.join(" "));
        }
        for d in &doubts {
            println!("Not checked: {d}.");
        }
    }
    Ok(code)
}
