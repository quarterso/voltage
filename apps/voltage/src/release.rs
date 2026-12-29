//! `voltage release FOLDER --to RELEASE --rev B --by NAME` (row 97): a frozen copy of a design package with a record of every
//! file and its SHA-256. `voltage release --verify RELEASE` says whether the copy is still what was released.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::{Path, PathBuf};

use serde_json::json;

use crate::answers::line;

pub const USAGE: &str = "usage: voltage release FOLDER --to RELEASE --rev NAME --by NAME [--json]\n       voltage release --verify RELEASE [--sum SHA256] [--json]\n         copies a design folder to a new folder and writes MANIFEST.csv there, with the size and SHA-256 of every file. Hidden files, locks, autosaves and backup folders are not copied, and are listed. --verify compares the files with the record; --sum is the SHA-256 of the record that was printed at the release, kept somewhere else, and shows a record that was rewritten; exit codes: 0 released or as released, 2 could not run, 3 not as released, 5 as recorded, and no --sum to check the record with";

const RECORD: &str = "MANIFEST.csv";
const MOST_FILES: usize = 10_000;
const MOST_BYTES: u64 = 500_000_000;

pub(crate) fn left_out(name: &str, folder: bool) -> bool {
    name.starts_with('.') || name.starts_with('~') || name.starts_with("_autosave-") || if folder { name.ends_with("-backups") || name == "__pycache__" } else { name.ends_with(".lck") || name.ends_with(".bak") || name.ends_with("-bak") }
}

/// Every file below a folder, as its path from there with "/". A link is refused: it can lead out of the folder.
fn walk(root: &Path, below: &str, keep_all: bool, files: &mut Vec<String>, skipped: &mut Vec<String>, depth: usize) -> Result<(), String> {
    if depth > 30 {
        return Err("the folders go too deep".into());
    }
    let here = root.join(below);
    let entries = std::fs::read_dir(&here).map_err(|e| format!("{} was not opened: {e}", here.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("{} was not read: {e}", here.display()))?;
        let name = entry.file_name().into_string().map_err(|n| format!("the name {} is not text", n.to_string_lossy()))?;
        let path = if below.is_empty() { name.clone() } else { format!("{below}/{name}") };
        let kind = entry.file_type().map_err(|e| format!("{path} was not read: {e}"))?;
        if !keep_all && left_out(&name, kind.is_dir()) {
            skipped.push(path);
        } else if kind.is_dir() {
            walk(root, &path, keep_all, files, skipped, depth + 1)?;
        } else if kind.is_file() {
            if name.contains(['\n', '\r', '\\']) || name != name.trim() {
                return Err(format!("the file {path} has a name that cannot be recorded"));
            }
            files.push(path);
        } else {
            return Err(format!("{path} is a link or a special file, which is not copied"));
        }
        if files.len() > MOST_FILES {
            return Err(format!("more than {MOST_FILES} files"));
        }
    }
    Ok(())
}

fn read(path: &Path) -> Result<Vec<u8>, String> {
    let meta = std::fs::symlink_metadata(path).map_err(|e| format!("{} was not opened: {e}", path.display()))?;
    if !meta.is_file() {
        return Err(format!("{} is not a file", path.display()));
    }
    if meta.len() > MOST_BYTES {
        return Err(format!("{} is larger than {} MB", path.display(), MOST_BYTES / 1_000_000));
    }
    std::fs::read(path).map_err(|e| format!("{} was not opened: {e}", path.display()))
}

fn new_file(path: &Path, bytes: &[u8]) -> Result<(), String> {
    std::fs::OpenOptions::new().write(true).create_new(true).open(path).and_then(|mut f| f.write_all(bytes)).map_err(|e| format!("{} was not written: {e}", path.display()))
}

fn release(folder: &Path, to: &Path, rev: &str, by: &str, as_json: bool) -> Result<i32, String> {
    let source = quarter_report::place::real(folder).map_err(|e| format!("{} was not opened: {e}", folder.display()))?;
    if to.symlink_metadata().is_ok() {
        return Err(format!("{} is there already. A release is never written over: name a new folder", to.display()));
    }
    let parent = to.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let parent = quarter_report::place::real(parent).map_err(|e| format!("the folder for {} was not opened: {e}", to.display()))?;
    if quarter_report::place::lies_in(&parent, &source) {
        return Err("the release would be inside the folder that it copies".into());
    }
    let (mut files, mut skipped) = (vec![], vec![]);
    walk(&source, "", false, &mut files, &mut skipped, 0)?;
    files.sort();
    skipped.sort();
    if files.is_empty() {
        return Err(format!("{} has no file to release", folder.display()));
    }
    if files.iter().any(|f| f.eq_ignore_ascii_case(RECORD)) {
        return Err(format!("the folder has a {RECORD} of its own, so it looks like a release already"));
    }
    // --verify never opens a name with ":", which can name a drive, so such a file is not released either.
    if let Some(f) = files.iter().find(|f| f.contains(':')) {
        return Err(format!("the file {f} has a \":\" in its name, which cannot be recorded. Rename it"));
    }
    std::fs::create_dir(to).map_err(|e| format!("{} was not made: {e}", to.display()))?;
    let mut record = line(&["Voltage release", rev, by, &quarter_report::today()]) + &line(&["File", "Bytes", "SHA-256"]);
    for f in &files {
        let bytes = read(&source.join(f))?;
        let target = to.join(f);
        if let Some(dir) = target.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("{} was not made: {e}", dir.display()))?;
        }
        new_file(&target, &bytes)?;
        record += &line(&[f, &bytes.len().to_string(), &quarter_report::sha256(&bytes)]);
    }
    record += &line(&["end", &files.len().to_string()]);
    // The record is written last, so that a release that stopped half way has none and does not verify.
    new_file(&to.join(RECORD), record.as_bytes())?;
    let sum = quarter_report::sha256(record.as_bytes());
    if as_json {
        println!("{:#}", json!({"released": to.display().to_string(), "revision": rev, "by": by, "files": files.len(), "record_sha256": sum, "left_out": skipped}));
    } else {
        println!("Released revision {rev}: {} files in {}, recorded in {RECORD}.", files.len(), to.display());
        if !skipped.is_empty() {
            println!("Not copied: {}.", skipped.join(", "));
        }
        println!("SHA-256 of the record: {sum}\nKeep it somewhere else, and check the release with: voltage release --verify RELEASE --sum SUM");
    }
    Ok(0)
}

/// A release as it is on the disk, held against its own record.
pub(crate) struct Held {
    pub rev: String,
    pub by: String,
    pub date: String,
    /// The SHA-256 of the record.
    pub sum: String,
    /// Each file that is recorded, with its SHA-256.
    pub files: BTreeMap<String, String>,
    pub wrong: Vec<String>,
}

pub(crate) fn held(folder: &Path, sum: Option<&str>) -> Result<Held, String> {
    let bytes = read(&folder.join(RECORD))?;
    let got = quarter_report::sha256(&bytes);
    let text = String::from_utf8(bytes).map_err(|_| format!("{RECORD} is not UTF-8 text"))?;
    let rows = crate::csv::parse(&text, ',');
    let whole = rows.len() >= 4 && text.ends_with('\n') && rows[0].len() == 4 && rows[0][0] == "Voltage release" && rows[rows.len() - 1].len() == 2 && rows[rows.len() - 1][0] == "end" && rows[rows.len() - 1][1].parse::<usize>() == Ok(rows.len() - 3) && rows[2..rows.len() - 1].iter().all(|r| r.len() == 3);
    if !whole {
        return Err(format!("{RECORD} is not a whole record of a release"));
    }
    let mut wrong = vec![];
    if sum.is_some_and(|s| !s.eq_ignore_ascii_case(&got)) {
        wrong.push(format!("{RECORD} is not the record with the SHA-256 that you give"));
    }
    let mut listed = BTreeSet::from([RECORD.to_string()]);
    let recorded = &rows[2..rows.len() - 1];
    for r in recorded {
        let name = &r[0];
        // A name that leads out of the folder is never opened.
        if name.starts_with('/') || name.contains([':', '\\']) || name.split('/').any(|p| p == ".." || p.is_empty()) {
            return Err(format!("{RECORD} names a file outside the release: {name}"));
        }
        listed.insert(name.clone());
        let file: PathBuf = folder.join(name);
        match read(&file) {
            Ok(b) if r[1] == b.len().to_string() && r[2] == quarter_report::sha256(&b) => {}
            Ok(_) => wrong.push(format!("changed: {name}")),
            Err(_) if file.symlink_metadata().is_err() => wrong.push(format!("missing: {name}")),
            Err(e) => wrong.push(format!("not read: {e}")),
        }
    }
    let (mut there, mut skipped) = (vec![], vec![]);
    walk(folder, "", true, &mut there, &mut skipped, 0)?;
    there.sort();
    wrong.extend(there.iter().filter(|f| !listed.contains(*f) && !f.ends_with(".DS_Store")).map(|f| format!("added: {f}")));
    let files = recorded.iter().map(|r| (r[0].clone(), r[2].clone())).collect();
    Ok(Held { rev: rows[0][1].clone(), by: rows[0][2].clone(), date: rows[0][3].clone(), sum: got, files, wrong })
}

/// The files of a design folder that a release would copy, with their SHA-256.
pub(crate) fn now(folder: &Path) -> Result<BTreeMap<String, String>, String> {
    let (mut files, mut skipped) = (vec![], vec![]);
    walk(folder, "", false, &mut files, &mut skipped, 0)?;
    files.into_iter().map(|f| read(&folder.join(&f)).map(|b| (f, quarter_report::sha256(&b)))).collect()
}

fn verify(folder: &Path, sum: Option<&str>, as_json: bool) -> Result<i32, String> {
    let Held { rev, by, date, sum: got, files: recorded, wrong } = held(folder, sum)?;
    let code = if !wrong.is_empty() { 3 } else if sum.is_none() { 5 } else { 0 };
    if as_json {
        println!("{:#}", json!({"revision": rev, "by": by, "date": date, "files": recorded.len(), "record_sha256": got, "wrong": wrong, "exit_code": code}));
    } else {
        println!("Revision {rev}, released by {by} on {date}, {} files.", recorded.len());
        wrong.iter().for_each(|w| println!("[FAIL] {w}"));
        if wrong.is_empty() {
            println!("[PASS] Every file is as recorded, and no file was added.");
        }
        if sum.is_none() {
            println!("[not checked] Whether {RECORD} itself was rewritten: give --sum with the SHA-256 from the release. It is now {got}.");
        }
    }
    Ok(code)
}

pub fn cli(args: impl Iterator<Item = String>) -> i32 {
    crate::cmd::code(run(args))
}

fn run(mut args: impl Iterator<Item = String>) -> Result<i32, String> {
    let (mut folder, mut to, mut rev, mut by, mut check, mut sum, mut as_json) = (None, None, None, None, None, None, false);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--to" => to = Some(PathBuf::from(crate::cmd::next(&a, &mut args)?)),
            "--rev" => rev = Some(crate::cmd::next(&a, &mut args)?),
            "--by" => by = Some(crate::cmd::next(&a, &mut args)?),
            "--verify" => check = Some(PathBuf::from(crate::cmd::next(&a, &mut args)?)),
            "--sum" => sum = Some(crate::cmd::next(&a, &mut args)?),
            "--json" => as_json = true,
            x if x.starts_with("--") => return Err(USAGE.into()),
            _ if folder.is_none() => folder = Some(PathBuf::from(a)),
            _ => return Err(USAGE.into()),
        }
    }
    match (check, folder, to, rev, by) {
        (Some(check), None, None, None, None) => verify(&check, sum.as_deref(), as_json),
        (None, Some(folder), Some(to), Some(rev), Some(by)) if sum.is_none() && !rev.trim().is_empty() && !by.trim().is_empty() => release(&folder, &to, rev.trim(), by.trim(), as_json),
        _ => Err(USAGE.into()),
    }
}
