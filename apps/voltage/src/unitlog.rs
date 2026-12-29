//! `voltage log FILE.csv` (row 146): the rework and modification log of boards, by serial number. A line is added at the
//! end; no line is changed or removed.

use std::path::{Path, PathBuf};

use serde_json::json;

use crate::answers::line;

pub const USAGE: &str = "usage: voltage log FILE.csv --serial S --kind rework|modification|check|fault --by NAME --text WHAT [--board REVISION]\n       voltage log FILE.csv [--serial S] [--json]\n         the rework and modification log of boards. With --text one line is added, with the date of today; without it the lines are shown, for one serial number or all. Runs of one user on one computer wait for each other. When somebody else changed the log in between, nothing is added and the exit code is 2; let only one person at a time add to a log in a shared folder; exit codes: 0 added or shown, 2 could not run, 5 no line for that serial number";

const HEAD: [&str; 6] = ["Date", "Serial", "Revision", "Kind", "What", "By"];
const KINDS: [&str; 4] = ["rework", "modification", "check", "fault"];

/// The text of the log and its lines, or nothing when there is no file yet. A file that is not a whole log is refused.
fn read(path: &Path) -> Result<Option<(String, Vec<Vec<String>>)>, String> {
    let text = match quarter_report::read_text(path, crate::csv::LARGEST_CAPTURE) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("{} was not opened: {e}", path.display())),
    };
    let mut rows = crate::csv::parse(&text, ',');
    let whole = text.ends_with('\n') && rows.first().is_some_and(|r| r.iter().map(String::as_str).eq(HEAD)) && rows.iter().all(|r| r.len() == HEAD.len());
    if !whole {
        return Err(format!("{} is not a whole log of Voltage, so it is left as it is", path.display()));
    }
    rows.remove(0);
    Ok(Some((text, rows)))
}

/// A cell that a spreadsheet would run as a formula.
fn cell(s: &str) -> String {
    let s = s.trim();
    if s.starts_with(['=', '@', '+', '-']) { format!("'{s}") } else { s.to_string() }
}

pub fn cli(args: impl Iterator<Item = String>) -> i32 {
    crate::cmd::code(run(args))
}

fn run(mut args: impl Iterator<Item = String>) -> Result<i32, String> {
    let (mut file, mut serial, mut kind, mut by, mut text, mut board, mut as_json) = (None, None, None, None, None, None, false);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--serial" => serial = Some(cell(&crate::cmd::next(&a, &mut args)?)),
            "--kind" => kind = Some(crate::cmd::next(&a, &mut args)?),
            "--by" => by = Some(cell(&crate::cmd::next(&a, &mut args)?)),
            "--text" => text = Some(cell(&crate::cmd::next(&a, &mut args)?)),
            "--board" => board = Some(cell(&crate::cmd::next(&a, &mut args)?)),
            "--json" => as_json = true,
            x if x.starts_with("--") => return Err(USAGE.into()),
            _ if file.is_none() => file = Some(PathBuf::from(a)),
            _ => return Err(USAGE.into()),
        }
    }
    let Some(file) = file else { return Err(USAGE.into()) };
    if !file.extension().is_some_and(|e| e.eq_ignore_ascii_case("csv")) {
        return Err(format!("{} does not end with .csv", file.display()));
    }
    // From before it is read until it is written: two that add a line at one moment both keep it.
    let _turn = if text.is_some() { Some(quarter_board::mine::hold(&file)?) } else { None };
    let was = read(&file)?;
    if let Some(what) = text {
        let (Some(serial), Some(kind), Some(by)) = (serial, kind, by) else { return Err("A line needs --serial, --kind, --by and --text".into()) };
        if serial.is_empty() || by.is_empty() || what.is_empty() {
            return Err("--serial, --by and --text may not be empty".into());
        }
        if !KINDS.contains(&kind.as_str()) {
            return Err(format!("--kind is one of {}", KINDS.join(", ")));
        }
        let new = line(&[&quarter_report::today(), &serial, board.as_deref().unwrap_or(""), &kind, &what, &by]);
        let was = was.map(|w| w.0);
        let all = was.clone().unwrap_or_else(|| line(&HEAD)) + &new;
        // All of it or nothing: a full disk must not leave half a log. Another person or another computer has a lock of its own,
        // so the log is written only while it is still what was read.
        quarter_link::whole_over(&file, was.as_deref().map(str::as_bytes), all).map_err(|e| format!("{} was not written: {e}", file.display()))?;
        println!("Added to {}: {serial}, {kind}: {what}.", file.display());
        return Ok(0);
    }
    if kind.is_some() || by.is_some() || board.is_some() {
        return Err("--kind, --by and --board go with --text".into());
    }
    let Some((_, rows)) = was else { return Err(format!("there is no log {}", file.display())) };
    let shown: Vec<_> = rows.iter().filter(|r| serial.as_ref().map_or(true, |s| r[1].eq_ignore_ascii_case(s))).collect();
    if as_json {
        println!("{:#}", json!(shown.iter().map(|r| json!({"date": r[0], "serial": r[1], "revision": r[2], "kind": r[3], "what": r[4], "by": r[5]})).collect::<Vec<_>>()));
    } else {
        for r in &shown {
            let revision = if r[2].is_empty() { String::new() } else { format!(" rev {}", r[2]) };
            println!("{}  {}{revision}  {}: {} ({})", r[0], r[1], r[3], r[4], r[5]);
        }
        println!("{} lines.", shown.len());
    }
    Ok(if shown.is_empty() { 5 } else { 0 })
}
