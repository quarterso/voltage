//! A sheet with points that a person answers, as a CSV file: a review sheet, or a list of tests to do again. It names the
//! version of the schematic that it is about, how many points it was made with, and it has a last line. So an answer is never
//! counted for another version, and a point that was taken out or cut off is not forgotten.

use std::collections::BTreeMap;

pub const HEAD: [&str; 5] = ["Item", "Point", "Answer", "By", "Note"];
const END: &str = "End of sheet";

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Row {
    pub item: String,
    pub point: String,
    pub answer: String,
    pub by: String,
    pub note: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Sheet {
    /// What it is about: the sum of the schematic, or of the old and the new one.
    pub about: String,
    pub rows: Vec<Row>,
    /// What is wrong with the sheet as a whole. No answer in it closes a point then.
    pub doubt: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum State {
    /// Closed by a person, in words.
    Closed(String),
    Failed(String),
    Open(String),
}

/// One sum for a schematic with all its sheets. The first file may be called anything, for versions often lie side by side.
pub fn sum(files: &[(String, Vec<u8>)]) -> String {
    let all: String = files.iter().enumerate().map(|(i, (n, b))| format!("{} {}\n", if i == 0 { "" } else { n }, quarter_report::sha256(b))).collect();
    quarter_report::sha256(all.as_bytes())
}

fn cell(s: &str) -> String {
    let s = s.replace(['\r', '\n'], " ");
    if s.contains([',', '"', ';', '\t']) { format!("\"{}\"", s.replace('"', "\"\"")) } else { s }
}

pub fn line(cells: &[&str]) -> String {
    cells.iter().map(|c| cell(c)).collect::<Vec<_>>().join(",") + "\n"
}

fn points(rows: &[&Row]) -> String {
    let all: String = rows.iter().map(|r| format!("{} {}\n", r.item, r.point.trim())).collect();
    quarter_report::sha256(all.as_bytes())
}

/// A new sheet with these points, all open.
pub fn write(kind: &str, about: &str, list: &[String]) -> String {
    let rows: Vec<Row> = list.iter().enumerate().map(|(i, p)| Row { item: (i + 1).to_string(), point: p.replace(['\r', '\n'], " ").trim().to_string(), ..Row::default() }).collect();
    let mut o = line(&[&format!("Voltage {kind}"), about]) + &line(&["Points", &rows.len().to_string(), &points(&rows.iter().collect::<Vec<_>>())]) + &line(&HEAD);
    rows.iter().for_each(|r| o += &line(&[&r.item, &r.point, "", "", ""]));
    o + END + "\n"
}

/// Reads a sheet that a person filled in. `about` is the version that it has to be about.
pub fn read(text: &str, kind: &str, about: &str) -> Result<Sheet, String> {
    let rows = crate::csv::read_text(text);
    let at = |r: usize, c: usize| rows.get(r).and_then(|r| r.get(c)).map_or("", |c| c.trim());
    if at(0, 0) != format!("Voltage {kind}") {
        return Err(format!("it is not a {kind} of Voltage"));
    }
    if !rows.iter().rev().find(|r| r.iter().any(|c| !c.trim().is_empty())).is_some_and(|r| r[0].trim() == END) {
        return Err(format!("its last line is not \"{END}\", as in a file that was cut off"));
    }
    if at(1, 0) != "Points" || HEAD.iter().enumerate().any(|(i, h)| at(2, i) != *h) {
        return Err("its first three lines were changed".into());
    }
    let many: usize = at(1, 1).parse().map_err(|_| "its line with the number of points was changed".to_string())?;
    let mut s = Sheet { about: at(0, 1).into(), ..Sheet::default() };
    for r in &rows[3..] {
        let c = |i: usize| r.get(i).map_or(String::new(), |c| c.trim().to_string());
        if r.iter().all(|c| c.trim().is_empty()) || c(0) == END {
            continue;
        }
        s.rows.push(Row { item: c(0), point: c(1), answer: c(2), by: c(3), note: r.iter().skip(4).map(|c| c.trim()).filter(|c| !c.is_empty()).collect::<Vec<_>>().join(", ") });
    }
    let mut first: BTreeMap<usize, Vec<&Row>> = BTreeMap::new();
    s.rows.iter().for_each(|r| if let Some(n) = r.item.parse().ok().filter(|n| (1..=many).contains(n)) { first.entry(n).or_default().push(r) });
    let made: Vec<&Row> = first.values().flatten().copied().collect();
    let doubt = if s.about != about {
        Some("The sheet was filled in for another version of the schematic. Start a new sheet for this one".to_string())
    } else if first.len() != many || made.len() != many {
        Some(format!("The sheet was made with {many} points, and {} of them are in it once", first.values().filter(|r| r.len() == 1).count()))
    } else if points(&made) != at(1, 2) {
        Some("The words of a point were changed after the sheet was made".to_string())
    } else {
        None
    };
    s.doubt = doubt;
    Ok(s)
}

impl Sheet {
    /// What an answer is worth. Only a clear word with a name under it closes a point.
    pub fn state(&self, r: &Row) -> State {
        let note = if r.note.is_empty() { String::new() } else { format!(". {}", r.note) };
        match r.answer.to_lowercase().as_str() {
            "" => State::Open("No answer yet.".into()),
            "not ok" | "no" | "fail" | "failed" | "nok" => State::Failed(format!("answered \"{}\"{}{note}", r.answer, if r.by.is_empty() { String::new() } else { format!(" by {}", r.by) })),
            "ok" | "yes" | "pass" | "passed" | "n/a" | "na" => {
                if let Some(d) = &self.doubt {
                    State::Open(format!("{d}."))
                } else if r.by.is_empty() {
                    State::Open("It has an answer and no name under By.".into())
                } else if r.answer.to_lowercase().starts_with('n') && r.note.is_empty() {
                    State::Open("\"n/a\" needs a reason under Note.".into())
                } else {
                    State::Closed(format!("{}: \"{}\" by {}{note}", r.point, r.answer, r.by))
                }
            }
            _ => State::Open(format!("The answer \"{}\" is none of ok, not ok, n/a.", r.answer)),
        }
    }
}

/// The sheet at this place, read; or a new one, written there. The second says whether it is new.
pub fn at(path: &std::path::Path, kind: &str, about: &str, list: &[String]) -> Result<(Sheet, bool), String> {
    let no = |e: String| format!("{} was not read: {e}", path.display());
    match quarter_report::read_file(path, crate::csv::LARGEST_CAPTURE) {
        Ok(b) => read(&String::from_utf8(b).map_err(|_| no("it is not a UTF-8 file".into()))?, kind, about).map(|s| (s, false)).map_err(no),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let text = write(kind, about, list);
            let made = std::fs::OpenOptions::new().write(true).create_new(true).open(path).and_then(|mut f| std::io::Write::write_all(&mut f, text.as_bytes()));
            made.map_err(|e| format!("{} was not written: {e}", path.display()))?;
            Ok((read(&text, kind, about)?, true))
        }
        Err(e) => Err(no(e.to_string())),
    }
}
