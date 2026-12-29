//! `voltage annotate DRAWING [--all] [--dry-run]`: reference designators for the parts of a KiCad drawing and the sheets it
//! shows. The rules are in `quarter_board::annotate`; this reads the files, says what would change and writes it.
//!
//! The write: every changed sheet is kept as NAME.before beside it (the one before the last run; an older NAME.before is
//! replaced), and the sheet itself is rewritten in place. Nothing else in a file changes. A file that is read-only is not
//! written, and then none is.

use std::path::{Path, PathBuf};

use quarter_board::annotate::{apply, plan, project_uses};

pub struct Outcome {
    pub lines: Vec<String>,
    /// 0 done or nothing to do, 2 refused, 3 a duplicate or clash was found (FAIL).
    pub code: i32,
}

fn refuse(why: String) -> Outcome {
    Outcome { lines: vec![why], code: 2 }
}

pub fn run(file: &Path, all: bool, dry: bool) -> Outcome {
    if !file.extension().is_some_and(|e| e.eq_ignore_ascii_case("kicad_sch")) {
        return refuse(format!("{}: file type not supported. Use a .kicad_sch file.", file.display()));
    }
    let folder: PathBuf = file.parent().map(Path::to_path_buf).unwrap_or_default();
    let first = match quarter_report::read_text(file, crate::csv::LARGEST_CAPTURE) {
        Ok(t) => t,
        Err(e) => return refuse(format!("{} was not opened: {e}.", file.display())),
    };
    let (mut names, mut docs, uses) = match project_uses(&first, &|n| quarter_report::read_text(quarter_engine::reach::beside(&folder, n), crate::csv::LARGEST_CAPTURE).ok()) {
        Ok(p) => p,
        Err(e) => return refuse(format!("{} was not opened: {e}.", file.display())),
    };
    names[0] = file.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let p = plan(&docs, &names, all);
    let mut lines = vec![format!("Numbering {} in the order sheet, top to bottom, left to right: {}.", if all { "all parts again" } else { "the parts without a number" }, names.join(", "))];
    if !p.fails.is_empty() && !all {
        lines.extend(p.fails.iter().cloned());
        lines.push(format!("FAIL: {} reference{} used twice or on different symbols. Nothing was changed. --all numbers every part again.", p.fails.len(), if p.fails.len() == 1 { " is" } else { "s are" }));
        return Outcome { lines, code: 3 };
    }
    // A sheet file shown more than once: KiCad keeps a reference for each use, and one number written into the file
    // would be the same number for every use. Refused, so that two parts never get one reference.
    let mut shared: Vec<usize> = p.changes.iter().map(|c| c.sheet).filter(|&k| uses.get(k).is_some_and(|u| *u > 1)).collect();
    shared.dedup();
    if !shared.is_empty() {
        for k in shared {
            lines.push(format!("{} is shown {} times as a sheet, and its parts would need a number for each time. Annotate does not write numbers for each use yet.", names[k], uses[k]));
        }
        lines.push("Not numbered: a sheet used more than once has parts to number. Number them in KiCad. Nothing was written.".into());
        return Outcome { lines, code: 2 };
    }
    for c in &p.changes {
        lines.push(format!("  {} -> {}  {} at {},{}", c.from, c.to, names[c.sheet], quarter_board::node::mm(c.at.0), quarter_board::node::mm(c.at.1)));
    }
    if p.changes.is_empty() {
        lines.push("Nothing to change: every part has its number.".into());
        return Outcome { lines, code: 0 };
    }
    if dry {
        lines.push(format!("{} parts would change. Dry run: nothing was written.", p.changes.len()));
        return Outcome { lines, code: 0 };
    }
    if let Err(e) = apply(&mut docs, &p) {
        lines.push(format!("Not numbered: {e}. Nothing was written."));
        return Outcome { lines, code: 2 };
    }
    let changed: std::collections::BTreeSet<usize> = p.changes.iter().map(|c| c.sheet).collect();
    let paths: Vec<(usize, PathBuf)> = changed.iter().map(|&k| (k, if k == 0 { file.to_path_buf() } else { folder.join(&names[k]) })).collect();
    if let Some((_, f)) = paths.iter().find(|(_, f)| std::fs::metadata(f).is_ok_and(|m| m.permissions().readonly())) {
        lines.push(format!("{} is read-only. Nothing was written.", f.display()));
        return Outcome { lines, code: 2 };
    }
    for (k, f) in &paths {
        let mut b = f.file_name().unwrap_or_default().to_os_string();
        b.push(".before");
        let back = f.with_file_name(b);
        let done = std::fs::copy(f, &back).map(drop).and_then(|()| quarter_link::whole(f, docs[*k].text()));
        if let Err(e) = done {
            lines.push(format!("{} was not written: {e}.", f.display()));
            return Outcome { lines, code: 2 };
        }
        lines.push(format!("Wrote {}. The file as it was is kept as {}.", f.display(), back.file_name().unwrap_or_default().to_string_lossy()));
    }
    lines.push(format!("{} parts numbered.", p.changes.len()));
    Outcome { lines, code: 0 }
}
