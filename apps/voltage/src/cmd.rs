//! What the commands with a report share: their options, and how they end. The words first, then the files, then the code.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::PathBuf;

use quarter_report::Report;

#[derive(Default)]
pub struct Opts {
    pub to: Vec<PathBuf>,
    pub company: String,
    pub json: bool,
    pub force: bool,
}

impl Opts {
    /// Takes one of the shared options. False when it is none of them.
    pub fn take(&mut self, a: &str, args: &mut impl Iterator<Item = String>) -> Result<bool, String> {
        match a {
            "--json" => self.json = true,
            "--force" => self.force = true,
            "--company" => self.company = next(a, args)?,
            "--to" => {
                let f = PathBuf::from(next(a, args)?);
                if !["html", "htm", "xlsx"].iter().any(|k| f.extension().is_some_and(|e| e.eq_ignore_ascii_case(k))) {
                    return Err(format!("{} ends with none of .html, .xlsx", f.display()));
                }
                self.to.push(f);
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// Prints the words or the JSON, writes the files, and gives the exit code.
    pub fn end(&self, r: &Report, words: &str, json: &serde_json::Value) -> Result<i32, String> {
        let mut pages = vec![];
        for f in &self.to {
            let xlsx = f.extension().is_some_and(|e| e.eq_ignore_ascii_case("xlsx"));
            pages.push((f, if xlsx { quarter_report::book::book(r).map_err(|e| format!("{} was not written: {e}", f.display()))? } else { quarter_report::page::page(r).into_bytes() }));
        }
        // The verdict first: a file that cannot be written must not hide it.
        if self.json { println!("{json:#}") } else { print!("{words}") }
        let mut written = true;
        for (f, bytes) in pages {
            let mut open = std::fs::OpenOptions::new();
            if self.force { open.write(true).create(true).truncate(true) } else { open.write(true).create_new(true) };
            if let Err(e) = open.open(f).and_then(|mut o| o.write_all(&bytes)) {
                let there = e.kind() == std::io::ErrorKind::AlreadyExists;
                eprintln!("{} was not written: {}.", f.display(), if there { "it is there already, and may have been handed in. Use --force to replace it, or name another file".into() } else { e.to_string() });
                written = false;
            }
        }
        Ok(if written { r.exit_code() } else { 2 })
    }
}

/// The files, the options of its own with their values, and the shared options.
pub type Given = (Vec<String>, BTreeMap<String, String>, Opts);

/// Reads the words of a command. Every option in `own` has a value.
pub fn split(mut args: impl Iterator<Item = String>, usage: &str, own: &[&str]) -> Result<Given, String> {
    let (mut files, mut mine, mut opts) = (vec![], BTreeMap::new(), Opts::default());
    while let Some(a) = args.next() {
        if own.contains(&a.as_str()) {
            let v = next(&a, &mut args)?;
            if mine.insert(a.clone(), v).is_some() {
                return Err(format!("{a} is given twice"));
            }
        } else if opts.take(&a, &mut args)? {
            continue;
        } else if a.starts_with("--") {
            return Err(usage.into());
        } else {
            files.push(a);
        }
    }
    Ok((files, mine, opts))
}

/// A verdict that is a sentence and not a number.
pub fn verdict(place: &str, what: impl Into<String>, found: impl Into<String>, answer: quarter_report::Answer) -> quarter_report::Verdict {
    quarter_report::Verdict { place: vec![place.into()], what: what.into(), value: None, found: found.into(), least: None, most: None, unit: String::new(), answer }
}

pub fn source(name: &str, bytes: &[u8]) -> quarter_report::Source {
    quarter_report::Source { name: name.into(), sha256: quarter_report::sha256(bytes) }
}

/// A plain number in a cell; None when the cell is empty. The heading names the unit, so a cell with a unit of its own is
/// refused: `10n` under "Edge ns" could mean two things.
pub fn number(file: &str, row: &str, column: &str, cell: &str) -> Result<Option<f64>, String> {
    if cell.is_empty() {
        return Ok(None);
    }
    cell.parse::<f64>().ok().filter(|v| v.is_finite()).map(Some).ok_or_else(|| format!("{file}: {row}: {column} is \"{cell}\", and has to be a plain number"))
}

/// A day written 2026-12-24. Days in this form are in order as text.
pub fn day(s: &str) -> bool {
    let p: Vec<&str> = s.split('-').collect();
    let [y, m, d] = p.as_slice() else { return false };
    let number = |t: &str, long: usize| if t.len() == long && t.bytes().all(|b| b.is_ascii_digit()) { t.parse::<u32>().ok() } else { None };
    let (Some(y), Some(m), Some(d)) = (number(y, 4), number(m, 2), number(d, 2)) else { return false };
    let leap = y % 4 == 0 && y % 100 != 0 || y % 400 == 0;
    let last = match m {
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        1..=12 => 31,
        _ => 0,
    };
    (1..=last).contains(&d)
}

/// The words, the files and the code of a report whose verdicts are sentences. `more` stands under them.
pub fn finish(opts: &Opts, r: &Report, more: &str) -> Result<i32, String> {
    let mut words = format!("{}\n{}\n{}", r.headline(), r.summary, points(r));
    r.by_word.iter().for_each(|w| words += &format!("[by word]     {w}\n"));
    r.skipped.iter().for_each(|(w, y)| words += &format!("[not checked] {w}: {y}.\n"));
    words += more;
    let rows: Vec<_> = r.verdicts.iter().map(|v| serde_json::json!({"place": v.place.join(" "), "what": v.what, "verdict": v.answer.word(), "found": v.found, "why": v.answer.why()})).collect();
    let json = serde_json::json!({"headline": r.headline(), "summary": r.summary, "exit_code": r.exit_code(), "rows": rows, "by_a_person": r.by_word, "notes": more.lines().collect::<Vec<_>>()});
    opts.end(r, &words, &json)
}

pub fn next(a: &str, args: &mut impl Iterator<Item = String>) -> Result<String, String> {
    args.next().ok_or_else(|| format!("{a} needs a value"))
}

/// The exit code of a command, with its reason on the error line when it was refused.
pub fn code(r: Result<i32, String>) -> i32 {
    r.unwrap_or_else(|e| {
        // A usage alone does not say what is wrong, so that comes before it.
        if e.starts_with("usage: voltage ") {
            eprintln!("{}\n{e}", quarter_report::usage::reason(&e, "voltage", &std::env::args().skip(1).collect::<Vec<_>>()));
        } else {
            eprintln!("{}.", e.trim_end_matches('.'));
        }
        2
    })
}

/// The lines of a report whose verdicts are sentences and not numbers: "[PASS] Every component has a value".
pub fn points(r: &Report) -> String {
    use quarter_report::Answer;
    r.sorted().into_iter().map(|v| {
        let tag = match v.answer { Answer::Crossed => "[FAIL]       ", Answer::NotChecked(_) => "[not checked]", Answer::Held => "[PASS]       " };
        let found = if v.found.is_empty() { String::new() } else { format!(": {}", v.found) };
        format!("{tag} {} {}{}. {}", v.place.join(" "), v.what, found.trim_end_matches('.'), v.answer.why()).trim_end().to_string() + "\n"
    }).collect()
}

/// The lines of the verdicts, as every command writes them.
pub fn lines(r: &Report) -> String {
    use quarter_report::Answer;
    r.sorted().into_iter().map(|v| {
        let tag = match v.answer { Answer::Crossed => "[FAIL]       ", Answer::NotChecked(_) => "[not checked]", Answer::Held => "[PASS]       " };
        let found = if v.found.is_empty() { String::new() } else { format!(" is {}", v.found) };
        let limit = v.range();
        format!("{tag} {} {}{found}{}. {}", v.place.iter().filter(|p| !p.is_empty()).cloned().collect::<Vec<_>>().join(" "), v.what, if limit.is_empty() { String::new() } else { format!(", limit {limit}") }, v.answer.why()).trim_end().to_string() + "\n"
    }).collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_day_is_one_of_the_calendar() {
        for (s, is) in [("2026-12-24", true), ("2028-02-29", true), ("2026-02-29", false), ("2026-13-01", false), ("2026-04-31", false), ("24.12.2026", false), ("2026-1-2", false), ("", false)] {
            assert_eq!(super::day(s), is, "{s}");
        }
    }
}
