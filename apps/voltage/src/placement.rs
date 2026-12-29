//! `voltage place BOARD.kicad_pcb --to POS.csv` (row 92): the component placement file that an assembly house asks for, in the
//! columns that KiCad writes: Ref, Val, Package, PosX, PosY, Rot, Side. Millimetres, x to the right and y up. The turn is the
//! one of the board file, counter clockwise, from above -180 to 180 degrees.

use std::io::Write;
use std::path::PathBuf;

use serde_json::json;

use crate::answers::line;
use crate::board_check::{order, sorted};

pub const USAGE: &str = "usage: voltage place BOARD.kicad_pcb --to POS.csv [--aux-origin] [--smd-only] [--with-dnp] [--force] [--json]\n         the component placement file of a board (Ref,Val,Package,PosX,PosY,Rot,Side in mm, y up). Not included, and listed: footprints excluded from position files and parts marked DNP (--with-dnp keeps these). Mounting holes are listed with their size and place, in the coordinates of the file. --aux-origin measures from the drill and place file origin of the board; exit codes: 0 written, 2 could not run, 3 two footprints have one reference (nothing written), 5 written, and a footprint without a reference is missing from it";

/// -180 < turn <= 180.
pub fn rotation(deg: f64) -> f64 {
    let d = deg.rem_euclid(360.);
    if d > 180. { d - 360. } else { d }
}

fn six(v: f64) -> String {
    format!("{:.6}", if v.abs() < 5e-7 { 0. } else { v })
}

/// A cell that a spreadsheet would run as a formula.
fn cell(s: &str) -> String {
    if s.starts_with('=') || s.starts_with('@') { format!("'{s}") } else { s.to_string() }
}

pub fn cli(args: impl Iterator<Item = String>) -> i32 {
    crate::cmd::code(run(args))
}

fn run(mut args: impl Iterator<Item = String>) -> Result<i32, String> {
    let (mut file, mut to) = (None, None);
    let (mut aux, mut smd, mut with_dnp, mut force, mut as_json) = (false, false, false, false, false);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--to" => to = Some(PathBuf::from(crate::cmd::next(&a, &mut args)?)),
            "--aux-origin" => aux = true,
            "--smd-only" => smd = true,
            "--with-dnp" => with_dnp = true,
            "--force" => force = true,
            "--json" => as_json = true,
            x if x.starts_with("--") => return Err(USAGE.into()),
            _ if file.is_none() => file = Some(a),
            _ => return Err(USAGE.into()),
        }
    }
    let (Some(file), Some(to)) = (file, to) else { return Err(USAGE.into()) };
    if !to.extension().is_some_and(|e| e.eq_ignore_ascii_case("csv")) {
        return Err(format!("{} does not end with .csv", to.display()));
    }
    let board = crate::pcb::load(file.as_ref())?;
    let twice = board.twice();
    if !twice.is_empty() {
        println!("FAIL: more than one footprint has the reference {}. Nothing was written: the file would place one part twice.", twice.join(", "));
        return Ok(3);
    }
    let origin = if aux { board.aux } else { (0., 0.) };
    let (mut excluded, mut dnp, mut unnamed, mut not_smd, mut rows) = (vec![], vec![], vec![], vec![], vec![]);
    for f in &board.feet {
        let r = f.reference.clone();
        if f.has("exclude_from_pos_files") {
            excluded.push(r);
        } else if f.has("dnp") && !with_dnp {
            dnp.push(r);
        } else if r.is_empty() || r.contains('*') || r.ends_with('?') {
            unnamed.push(format!("{} at {}, {}", f.package, f.at.0, f.at.1));
        } else if smd && !f.has("smd") {
            not_smd.push(r);
        } else {
            rows.push(f);
        }
    }
    if rows.is_empty() {
        return Err("the board has no footprint to place, so nothing was written".into());
    }
    rows.sort_by_key(|f| order(&f.reference));
    let mut text = line(&["Ref", "Val", "Package", "PosX", "PosY", "Rot", "Side"]);
    for f in &rows {
        let (x, y) = (six(f.at.0 - origin.0), six(origin.1 - f.at.1));
        text += &line(&[&cell(&f.reference), &cell(&f.value), &cell(&f.package), &x, &y, &six(rotation(f.turn)), if f.back { "bottom" } else { "top" }]);
    }
    let mut open = std::fs::OpenOptions::new();
    if force { open.write(true).create(true).truncate(true) } else { open.write(true).create_new(true) };
    open.open(&to).and_then(|mut o| o.write_all(text.as_bytes())).map_err(|e| format!("{} was not written: {e}. A file that is there is replaced with --force only", to.display()))?;
    let bottom = rows.iter().filter(|f| f.back).count();
    // A hole for a screw is nothing to place, and a person looks for it here all the same.
    // Most are kept out of position files on the board; one that is not is a row like any other part.
    let holes: Vec<_> = board.feet.iter().filter(|f| f.is_mounting_hole()).flat_map(|f| {
        let row = rows.iter().any(|r| std::ptr::eq(*r, f));
        f.named_holes().into_iter().map(move |(n, b)| (n, b, b.at.0 - origin.0, origin.1 - b.at.1, row))
    }).collect();
    let circles = board.edges.iter().filter(|e| matches!(e, crate::pcb::Edge::Circle(..))).count();
    let (excluded, dnp, not_smd) = (sorted(excluded), sorted(dnp), sorted(not_smd));
    if as_json {
        println!("{:#}", json!({"written": to.display().to_string(), "parts": rows.len(), "top": rows.len() - bottom, "bottom": bottom, "excluded": excluded, "dnp": dnp, "not_smd": not_smd, "no_reference": unnamed, "mounting_holes": holes.iter().map(|(n, b, x, y, row)| json!({"ref": n, "mm": [b.size.0, b.size.1], "x": x, "y": y, "plated": b.plated, "in_the_file": row})).collect::<Vec<_>>(), "outline_circles": circles, "origin": [origin.0, origin.1]}));
    } else {
        println!("{} parts written to {}: {} on the top, {bottom} on the bottom.", rows.len(), to.display(), rows.len() - bottom);
        for (what, list) in [("excluded from position files", &excluded), ("marked DNP", &dnp), ("not SMD", &not_smd)] {
            if !list.is_empty() {
                println!("Not included, {what}: {}.", list.join(", "));
            }
        }
        for (n, b, x, y, row) in &holes {
            println!("Mounting hole {n}, {} the file: {}, {}, at {x:.3}, {y:.3}.", if *row { "a row of" } else { "not in" }, crate::survey::hole_size(b), if b.plated { "plated" } else { "unplated" });
        }
        if circles > 0 {
            println!("{circles} circles on Edge.Cuts are not in this list. They can be holes too.");
        }
        if !unnamed.is_empty() {
            println!("[not checked] Missing from the file, no reference: {}. Annotate the schematic and update the board.", unnamed.join("; "));
        }
        println!("Units mm, x to the right, y up, from the {}. The turn is the one of the board file, counter clockwise. An assembly house may count it differently: check one part of each package in their preview.", if aux { "drill and place file origin" } else { "page origin" });
    }
    Ok(if unnamed.is_empty() { 0 } else { 5 })
}
