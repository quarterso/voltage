//! A table that a person writes for a command: a heading and rows. An unknown column, a column that stands twice, a row with
//! another number of cells (as a decimal comma makes) and a cut file are refused.

pub struct Table {
    head: Vec<String>,
    pub rows: Vec<Vec<String>>,
    pub bytes: Vec<u8>,
}

impl Table {
    pub fn has(&self, name: &str) -> bool {
        self.head.iter().any(|h| h == name)
    }

    /// The cell of a row under this heading, "" when the table has no such column.
    pub fn get<'a>(&self, row: &'a [String], name: &str) -> &'a str {
        self.head.iter().position(|h| h == name).and_then(|i| row.get(i)).map_or("", |c| c.trim())
    }
}

/// `known` and `needed` are names of columns in small letters.
pub fn read(path: &str, known: &[&str], needed: &[&str]) -> Result<Table, String> {
    let bytes = quarter_report::read_file(path, crate::csv::LARGEST_CAPTURE).map_err(|e| format!("{path} was not opened: {e}"))?;
    if let Some(why) = crate::work::cut_off(&bytes) {
        return Err(format!("{path}: {why}"));
    }
    let text = String::from_utf8(bytes.clone()).map_err(|_| format!("{path} is not UTF-8 text"))?;
    let mut rows = crate::csv::read_text(&text);
    if rows.len() < 2 {
        return Err(format!("{path} has no heading and rows"));
    }
    let head: Vec<String> = rows.remove(0).iter().map(|c| c.trim().to_lowercase()).collect();
    if let Some(c) = head.iter().find(|c| !known.contains(&c.as_str())) {
        return Err(format!("{path}: the column {c} is not one of {}", known.join(", ")));
    }
    if let Some((_, c)) = head.iter().enumerate().find(|(k, c)| head[..*k].contains(c)) {
        return Err(format!("{path}: the column {c} is there twice"));
    }
    if let Some(n) = needed.iter().find(|n| !head.iter().any(|h| h == *n)) {
        return Err(format!("{path} has no column {n}"));
    }
    if let Some(i) = rows.iter().position(|r| r.len() != head.len()) {
        return Err(format!("{path}: row {} has {} cells and the heading has {}. A decimal comma splits a number in two", i + 2, rows[i].len(), head.len()));
    }
    rows.retain(|r| r.iter().any(|c| !c.trim().is_empty()));
    if rows.is_empty() {
        return Err(format!("{path} has a heading and no rows"));
    }
    Ok(Table { head, rows, bytes })
}
