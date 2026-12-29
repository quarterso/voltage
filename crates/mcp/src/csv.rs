//! A small native CSV and TSV reader for `describe_file`: rows, columns and a guessed kind
//! per column. In a CSV it handles quoted fields, doubled quotes and newlines inside quotes.
//! It never returns cell values, only their shape.

use std::io::BufRead;

use serde::Serialize;

/// The kind a column looks like, from every non-empty cell in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Empty,
    Integer,
    Decimal,
    Boolean,
    Date,
    Datetime,
    Text,
}

fn kind_of(cell: &str) -> Kind {
    let s = cell.trim();
    if s.is_empty() {
        return Kind::Empty;
    }
    let lower = s.to_ascii_lowercase();
    if matches!(lower.as_str(), "true" | "false") {
        return Kind::Boolean;
    }
    let body = s.strip_prefix(['-', '+']).unwrap_or(s);
    if !body.is_empty() && body.bytes().all(|b| b.is_ascii_digit()) {
        return Kind::Integer;
    }
    let mut parts = body.splitn(2, '.');
    let (int, frac) = (parts.next().unwrap_or(""), parts.next());
    if let Some(frac) = frac {
        if !(int.is_empty() && frac.is_empty())
            && int.bytes().all(|b| b.is_ascii_digit())
            && frac.bytes().all(|b| b.is_ascii_digit())
        {
            return Kind::Decimal;
        }
    }
    if is_date(s) {
        return Kind::Date;
    }
    if s.len() > 10 && is_date(&s[..10]) && matches!(s.as_bytes()[10], b'T' | b' ') {
        return Kind::Datetime;
    }
    Kind::Text
}

/// YYYY-MM-DD with a plausible month and day.
fn is_date(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return false;
    }
    let digits = |r: std::ops::Range<usize>| b[r].iter().all(u8::is_ascii_digit);
    if !(digits(0..4) && digits(5..7) && digits(8..10)) {
        return false;
    }
    let m: u32 = s[5..7].parse().unwrap_or(0);
    let d: u32 = s[8..10].parse().unwrap_or(0);
    (1..=12).contains(&m) && (1..=31).contains(&d)
}

/// Two kinds seen in one column give this kind.
fn merge(a: Kind, b: Kind) -> Kind {
    use Kind::*;
    match (a, b) {
        (x, Empty) | (Empty, x) => x,
        (x, y) if x == y => x,
        (Integer, Decimal) | (Decimal, Integer) => Decimal,
        (Date, Datetime) | (Datetime, Date) => Datetime,
        _ => Text,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Column {
    pub name: String,
    pub kind: Kind,
    /// Cells that were empty (or missing on a short row).
    pub empty: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Description {
    pub format: &'static str,
    /// Data rows, not counting the header.
    pub rows: u64,
    pub columns: Vec<Column>,
    /// Rows whose field count is not the header's.
    pub ragged_rows: u64,
}

/// Split one record into fields. `line` may hold newlines from quoted fields. A quote opens a quoted field only as
/// the first sign of a field (RFC 4180), and never in a TSV, which has no quoting.
fn split(line: &str, delim: char) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let (mut in_q, mut start) = (false, true);
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if in_q {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    cur.push('"');
                    chars.next();
                } else {
                    in_q = false;
                }
            } else {
                cur.push(c);
            }
            continue;
        }
        if c == '"' && start && delim != '\t' {
            in_q = true;
        } else if c == delim {
            out.push(std::mem::take(&mut cur));
        } else {
            cur.push(c);
        }
        start = c == delim;
    }
    out.push(cur);
    out
}

/// Whether a quoted field is still open at the end of `line`, by the rules of [`split`]. `in_q` says whether one was
/// open at its beginning.
fn quote_open(line: &str, delim: char, mut in_q: bool) -> bool {
    if delim == '\t' {
        return false;
    }
    let mut start = !in_q;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if in_q {
            if c == '"' && chars.next_if_eq(&'"').is_none() {
                in_q = false;
            }
        } else {
            in_q = c == '"' && start;
            // The mark of the encoding stands before the first field of a file.
            start = c == delim || (start && c == '\u{feff}');
        }
    }
    in_q
}

/// Read records one at a time, joining lines while a quoted field is open. Each line is looked at once.
fn records<R: BufRead>(mut r: R, delim: char) -> impl Iterator<Item = std::io::Result<String>> {
    std::iter::from_fn(move || {
        let mut rec = String::new();
        let mut open = false;
        loop {
            let mut line = String::new();
            match r.read_line(&mut line) {
                Err(e) => return Some(Err(e)),
                Ok(0) => return if rec.is_empty() { None } else { Some(Ok(rec)) },
                Ok(_) => {
                    open = quote_open(&line, delim, open);
                    rec.push_str(&line);
                    if !open {
                        while rec.ends_with('\n') || rec.ends_with('\r') {
                            rec.pop();
                        }
                        return Some(Ok(rec));
                    }
                }
            }
        }
    })
}

/// Describe a delimited text file: header names, data row count, kinds.
pub fn describe<R: BufRead>(r: R, delim: char) -> std::io::Result<Description> {
    let mut recs = records(r, delim).filter(|rec| !matches!(rec, Ok(s) if s.is_empty()));
    let header = match recs.next() {
        Some(h) => split(h?.trim_start_matches('\u{feff}'), delim),
        None => {
            return Ok(Description {
                format: if delim == '\t' { "tsv" } else { "csv" },
                rows: 0,
                columns: Vec::new(),
                ragged_rows: 0,
            })
        }
    };
    let mut kinds = vec![Kind::Empty; header.len()];
    let mut empty = vec![0u64; header.len()];
    let (mut rows, mut ragged) = (0u64, 0u64);
    for rec in recs {
        let fields = split(&rec?, delim);
        rows += 1;
        if fields.len() != header.len() {
            ragged += 1;
        }
        for i in 0..header.len() {
            let k = fields.get(i).map(|f| kind_of(f)).unwrap_or(Kind::Empty);
            if k == Kind::Empty {
                empty[i] += 1;
            }
            kinds[i] = merge(kinds[i], k);
        }
    }
    let columns = header
        .into_iter()
        .zip(kinds)
        .zip(empty)
        .map(|((name, kind), empty)| Column { name: name.trim().to_string(), kind, empty })
        .collect();
    Ok(Description { format: if delim == '\t' { "tsv" } else { "csv" }, rows, columns, ragged_rows: ragged })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds() {
        assert_eq!(kind_of("42"), Kind::Integer);
        assert_eq!(kind_of("-3.50"), Kind::Decimal);
        assert_eq!(kind_of("2026-12-13"), Kind::Date);
        assert_eq!(kind_of("2026-12-13T09:30:00Z"), Kind::Datetime);
        assert_eq!(kind_of("TRUE"), Kind::Boolean);
        assert_eq!(kind_of("usd"), Kind::Text);
        assert_eq!(kind_of("2026-13-01"), Kind::Text);
        assert_eq!(kind_of("."), Kind::Text);
    }

    #[test]
    fn quoted_fields_and_newlines() {
        let data = "id,memo,amount\n1,\"rent, March\",1200.00\n2,\"two\nlines \"\"quoted\"\"\",15\n3,,\n";
        let d = describe(data.as_bytes(), ',').unwrap();
        assert_eq!(d.rows, 3);
        assert_eq!(d.ragged_rows, 0);
        assert_eq!(d.columns[0].kind, Kind::Integer);
        assert_eq!(d.columns[1].kind, Kind::Text);
        assert_eq!(d.columns[1].empty, 1);
        assert_eq!(d.columns[2].kind, Kind::Decimal);
    }

    #[test]
    fn empty_file() {
        let d = describe("".as_bytes(), ',').unwrap();
        assert_eq!(d.rows, 0);
        assert!(d.columns.is_empty());
    }

    /// An inch mark in the middle of a field is a mark, not the start of a quoted field (RFC 4180), and a TSV has
    /// no quoting at all.
    #[test]
    fn a_stray_quote_does_not_swallow_the_rest_of_the_file() {
        for (data, delim) in [("id\tpart\tnote\n1\tR1\t6\" lead\n2\tC1\tok\n3\tU1\tok\n", '\t'), ("id,part,note\n1,R1,6\" lead\n2,C1,ok\n3,U1,ok\n", ','), ("id\tpart\tnote\n1\tR1\t\"lead\n2\tC1\tok\n3\tU1\tok\n", '\t')] {
            let d = describe(data.as_bytes(), delim).unwrap();
            assert_eq!((d.rows, d.ragged_rows, d.columns.len()), (3, 0, 3), "{data:?}");
        }
        // A long file with one such mark near the top is read line by line, not again and again from the mark.
        let long = format!("id,note\n1,6\" lead\n{}", "2,ok ok ok ok ok ok ok ok ok ok ok ok\n".repeat(20_000));
        let d = describe(long.as_bytes(), ',').unwrap();
        assert_eq!((d.rows, d.ragged_rows), (20_001, 0));
        // A quoted field still holds commas, line breaks and doubled quotes, also behind the mark of the encoding.
        let d = describe("\u{feff}\"a\nb\",c\n\"1,\"\"2\"\"\n3\",4\n".as_bytes(), ',').unwrap();
        assert_eq!((d.rows, d.ragged_rows, d.columns[0].name.as_str()), (1, 0, "a\nb"));
    }
}
