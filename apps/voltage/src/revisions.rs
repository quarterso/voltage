//! `voltage revisions RELEASES` (row 149): the history of a design from its releases. Every folder that `voltage release` made is
//! held against its record, and the record against a register that is kept with the design. Then: what changed from one
//! revision to the next, and what changed in the design since the last one.
//!
//! When the register names the commit of each revision, the released files are held against that commit in Git, byte by byte,
//! and every file of the design has to be in Git. Git is only read, through the one door that the suite has for it.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use quarter_report::{Answer, Part, Report, Table};

use crate::cmd::verdict;
use crate::release::{held, left_out, now, Held};

pub const USAGE: &str = "usage: voltage revisions RELEASES [--register REGISTER.csv] [--design FOLDER] [--json] [--company NAME] [--to PAGE.html|TABLE.xlsx]... [--force]\n         the releases of a design, one folder each inside RELEASES, as voltage release makes them: whether each is still what was released, and what changed between them. REGISTER.csv: Revision,Record SHA-256,Why, in the order of the revisions, with the sum that voltage release printed; it shows a record that was rewritten or a release that is gone. With a column Commit (a commit or a tag of the Git project that --design is in) every released file has to be in that commit as it was released, and every file of the design has to be in Git. --design is the folder that is worked on, to see what changed in it since the last revision; exit codes: 0 every release is as recorded and in the register, 2 could not run, 3 one is not, 5 a record could not be checked";

/// The files that were added, changed and removed from one set to another.
fn changes(a: &BTreeMap<String, String>, b: &BTreeMap<String, String>) -> Vec<String> {
    let mut out: Vec<String> = b.iter().filter_map(|(f, sum)| match a.get(f) {
        None => Some(format!("added {f}")),
        Some(was) if was != sum => Some(format!("changed {f}")),
        _ => None,
    }).collect();
    out.extend(a.keys().filter(|f| !b.contains_key(*f)).map(|f| format!("removed {f}")));
    out
}

fn said(all: &[String]) -> String {
    if all.is_empty() { "no file".into() } else { all.join(", ") }
}

/// The files of a commit below the folder of the design: each with the name of its bytes in Git.
fn committed(design: &Path, commit: &str) -> Result<BTreeMap<String, String>, String> {
    let plain = |c: char| c.is_ascii_alphanumeric() || ['.', '_', '-', '/', '+'].contains(&c);
    if commit.starts_with('-') || commit.contains("..") || !commit.chars().all(plain) {
        return Err(format!("\"{commit}\" is no name of a commit or a tag"));
    }
    let git = quarter_engine::git::reads(design);
    let one = git.text(&["rev-parse", "--verify", "--quiet", &format!("{commit}^{{commit}}")]).map_err(|e| if e.is_empty() { format!("Git has no commit {commit}") } else { e })?;
    let out = git.bytes(&["ls-tree", "-r", "-z", one.trim()])?;
    let mut files = BTreeMap::new();
    for entry in out.split(|b| *b == 0).filter(|e| !e.is_empty()) {
        // "100644 blob 3b18e5...\tname"
        let words = std::str::from_utf8(entry).map_err(|_| "a name in Git is not text".to_string())?;
        let (head, name) = words.split_once('\t').ok_or("Git gave a list that is not understood")?;
        let oid = head.split(' ').nth(2).ok_or("Git gave a list that is not understood")?;
        files.insert(name.to_string(), oid.to_string());
    }
    Ok(files)
}

/// Whether the bytes that Git has are the file with this sum: as they are, with the line ends of Windows, or as the note that
/// Git LFS keeps in the place of a large file.
fn same(bytes: &[u8], sum: &str) -> bool {
    if quarter_report::sha256(bytes).eq_ignore_ascii_case(sum) {
        return true;
    }
    let Ok(text) = std::str::from_utf8(bytes) else { return false };
    if text.starts_with("version https://git-lfs.github.com/spec/") {
        return text.lines().any(|l| l.strip_prefix("oid sha256:").is_some_and(|o| o.trim().eq_ignore_ascii_case(sum)));
    }
    !text.contains('\r') && quarter_report::sha256(text.replace('\n', "\r\n").as_bytes()).eq_ignore_ascii_case(sum)
}

/// What is not the same in a release and in its commit, in words.
fn against_commit(design: &Path, commit: &str, released: &BTreeMap<String, String>) -> Result<Vec<String>, String> {
    let there = committed(design, commit)?;
    let mut wrong: Vec<String> = released.keys().filter(|f| !there.contains_key(*f)).map(|f| format!("{f} is not in it")).collect();
    // What a release leaves out on purpose is not missed.
    let aside = |f: &str| {
        let parts: Vec<&str> = f.split('/').collect();
        parts.iter().enumerate().any(|(i, p)| left_out(p, i + 1 < parts.len()))
    };
    wrong.extend(there.keys().filter(|f| !released.contains_key(*f) && !aside(f)).map(|f| format!("{f} is in it and was not released")));
    let both: Vec<(&String, &String, &String)> = released.iter().filter_map(|(f, sum)| there.get(f).map(|oid| (f, sum, oid))).collect();
    let asked: String = both.iter().map(|b| format!("{}\n", b.2)).collect();
    let said = quarter_engine::git::reads(design).give(&["cat-file", "--batch"], asked.into_bytes())?;
    if said.code != 0 {
        return Err(said.err.trim().to_string());
    }
    // For each: "oid blob SIZE", a line end, the bytes, a line end.
    let mut rest: &[u8] = &said.out;
    for (f, sum, oid) in both {
        let end = rest.iter().position(|b| *b == b'\n').ok_or("Git ended before its answer did")?;
        let head = String::from_utf8_lossy(&rest[..end]).into_owned();
        rest = &rest[end + 1..];
        let words: Vec<&str> = head.split(' ').collect();
        if words.len() == 3 && words[0] == oid.as_str() && words[1] == "blob" {
            let long: usize = words[2].parse().map_err(|_| "Git gave a size that is no number".to_string())?;
            if rest.len() <= long {
                return Err("Git ended before its answer did".into());
            }
            if !same(&rest[..long], sum) {
                wrong.push(format!("{f} is another one there"));
            }
            rest = &rest[long + 1..];
        } else {
            return Err(format!("Git has no bytes for {f}"));
        }
    }
    Ok(wrong)
}

pub fn cli(args: impl Iterator<Item = String>) -> i32 {
    crate::cmd::code(run(args))
}

fn run(args: impl Iterator<Item = String>) -> Result<i32, String> {
    let (files, own, opts) = crate::cmd::split(args, USAGE, &["--register", "--design"])?;
    let [folder] = files.as_slice() else { return Err(USAGE.into()) };
    // Every folder inside has to be a release: one that is not is named, and is not passed over.
    let mut inside: Vec<PathBuf> = vec![];
    for e in std::fs::read_dir(folder).map_err(|e| format!("{folder} was not opened: {e}"))? {
        let e = e.map_err(|e| format!("{folder} was not read: {e}"))?;
        if !e.file_name().to_string_lossy().starts_with('.') && e.file_type().is_ok_and(|t| t.is_dir() || t.is_symlink()) {
            inside.push(e.path());
        }
    }
    inside.sort();
    let mut verdicts = vec![];
    let mut all: Vec<(String, Held)> = vec![];
    for p in &inside {
        let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        match held(p, None) {
            Ok(h) => all.push((name, h)),
            Err(e) => verdicts.push(verdict(&name, "is a release", "", Answer::NotChecked(format!("{}.", e.trim_end_matches('.'))))),
        }
    }
    if all.is_empty() {
        return Err(format!("{folder} has no release in it"));
    }
    let mut sources = vec![];
    let mut by_commit = false;
    // Revision, sum, why, commit.
    let register: Option<Vec<[String; 4]>> = match own.get("--register") {
        None => None,
        Some(f) => {
            let table = crate::table::read(f, &["revision", "record sha-256", "why", "commit"], &["revision", "record sha-256", "why"])?;
            by_commit = table.has("commit");
            let mut rows: Vec<[String; 4]> = vec![];
            for row in &table.rows {
                let r = ["revision", "record sha-256", "why", "commit"].map(|c| table.get(row, c).to_string());
                if r[0].is_empty() || rows.iter().any(|x| x[0] == r[0]) {
                    return Err(format!("{f}: a row has no Revision, or {} has two rows", r[0]));
                }
                if r[1].len() != 64 || !r[1].bytes().all(|b| b.is_ascii_hexdigit()) {
                    return Err(format!("{f}: revision {}: the sum has to be the 64 figures that voltage release printed", r[0]));
                }
                rows.push(r);
            }
            sources.push(crate::cmd::source(f, &table.bytes));
            Some(rows)
        }
    };
    if by_commit && !own.contains_key("--design") {
        return Err("the register has commits: name the folder of the design in its Git project with --design".into());
    }
    let project: Option<PathBuf> = match own.get("--design").filter(|_| by_commit) {
        Some(d) => Some(quarter_report::place::real(d).map_err(|e| format!("{d} was not opened: {e}"))?),
        None => None,
    };
    // In the order of the register. Without one, by date, and that order is not sure for two of one day.
    match &register {
        Some(rows) => all.sort_by_key(|(name, h)| (rows.iter().position(|r| r[0] == h.rev).unwrap_or(usize::MAX), h.date.clone(), name.clone())),
        None => all.sort_by_key(|(name, h)| (h.date.clone(), name.clone())),
    }
    for (name, h) in &all {
        verdicts.push(verdict(name, format!("revision {}: every file is as it was released", h.rev), h.wrong.join("; "), if h.wrong.is_empty() { Answer::Held } else { Answer::Crossed }));
        if all.iter().filter(|o| o.1.rev == h.rev).count() > 1 {
            verdicts.push(verdict(name, format!("revision {}: one release has this name", h.rev), "another folder has the same revision", Answer::Crossed));
        }
        let what = format!("revision {}: its record is the one in the register", h.rev);
        let (found, answer) = match &register {
            None => (String::new(), Answer::NotChecked("There is no register, so a record that was rewritten would not show. Name one with --register.".into())),
            Some(rows) => match rows.iter().find(|r| r[0] == h.rev) {
                None => ("the register does not have this revision".into(), Answer::Crossed),
                Some(r) if !r[1].eq_ignore_ascii_case(&h.sum) => ("the record has another sum than in the register".into(), Answer::Crossed),
                Some(_) => (String::new(), Answer::Held),
            },
        };
        verdicts.push(verdict(name, what, found, answer));
        if let Some(p) = &project {
            let commit = register.iter().flatten().find(|r| r[0] == h.rev).map_or("", |r| r[3].as_str());
            let (found, answer) = if commit.is_empty() {
                (String::new(), Answer::NotChecked("The register names no commit for it.".into()))
            } else {
                match against_commit(p, commit, &h.files) {
                    Ok(wrong) if wrong.is_empty() => (format!("commit {commit}"), Answer::Held),
                    Ok(wrong) => (format!("commit {commit}: {}", wrong.join("; ")), Answer::Crossed),
                    Err(e) => (String::new(), Answer::NotChecked(format!("{}.", e.trim_end_matches('.')))),
                }
            };
            verdicts.push(verdict(name, format!("revision {}: its files are the ones of its commit", h.rev), found, answer));
        }
    }
    for r in register.iter().flatten().filter(|r| !all.iter().any(|a| a.1.rev == r[0])) {
        verdicts.push(verdict("Register", format!("revision {}: its release is there", r[0]), format!("no folder in {folder} has it"), Answer::Crossed));
    }
    let why = |rev: &str| register.iter().flatten().find(|r| r[0] == rev).map_or(String::new(), |r| r[2].clone());
    let mut rows = vec![];
    let mut more = String::new();
    for (i, (_, h)) in all.iter().enumerate() {
        let what = if i == 0 { format!("the first, {} files", h.files.len()) } else { said(&changes(&all[i - 1].1.files, &h.files)) };
        let because = why(&h.rev);
        more += &format!("Revision {}, {} by {}{}: {what}.\n", h.rev, h.date, h.by, if because.is_empty() { String::new() } else { format!(" ({because})") });
        rows.push(vec![h.rev.as_str().into(), h.date.as_str().into(), h.by.as_str().into(), because.into(), what.into(), h.sum.as_str().into()]);
    }
    if register.is_none() && all.windows(2).any(|w| w[0].1.date == w[1].1.date) {
        verdicts.push(verdict("Order", "of the revisions", "", Answer::NotChecked("Two releases are of one day, and only a register says which came first.".into())));
    }
    let last = &all[all.len() - 1].1;
    if let Some(d) = own.get("--design") {
        let files = now(d.as_ref())?;
        if let Some(p) = &project {
            let (found, answer) = match committed(p, "HEAD") {
                Err(e) => (String::new(), Answer::NotChecked(format!("{}.", e.trim_end_matches('.')))),
                // A file that was added and never committed is in no version yet.
                Ok(there) => {
                    let not: Vec<&str> = files.keys().filter(|f| !there.contains_key(*f)).map(String::as_str).collect();
                    if not.is_empty() { (String::new(), Answer::Held) } else { (format!("not in Git: {}", not.join(", ")), Answer::Crossed) }
                }
            };
            verdicts.push(verdict("Design", "every file is under version control", found, answer));
        }
        let since = changes(&last.files, &files);
        more += &if since.is_empty() { format!("{d} is the same as revision {}.\n", last.rev) } else { format!("{d} since revision {}: {}. This is not released.\n", last.rev, since.join(", ")) };
    }
    let r = Report {
        title: "Revisions of a design".into(),
        company: opts.company.clone(),
        made_by: format!("Voltage {}", env!("CARGO_PKG_VERSION")),
        date: quarter_report::today(),
        summary: format!("{} releases, the last is revision {}.", all.len(), last.rev),
        places: vec!["Folder".into()],
        limits: verdicts.len(),
        verdicts,
        parts: vec![Part::Table(Table { title: "Release record".into(), head: ["Revision", "Date", "By", "Why", "Changed", "Record SHA-256"].map(String::from).into(), rows })],
        sources,
        last_word: "Names and dates are as they were given at each release. Files are compared by their SHA-256; what changed inside a schematic is in voltage change.".into(),
        ..Report::default()
    };
    crate::cmd::finish(&opts, &r, &more)
}
