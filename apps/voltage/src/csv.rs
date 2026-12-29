//! A small CSV reader for bench and EDA exports: RFC 4180 quotes, CRLF line ends,
//! a UTF-8 byte-order mark, and a sniffed delimiter (comma, semicolon or tab).
//! Blank lines are dropped. Fields are kept raw; callers trim.

use std::path::Path;

/// Pick the delimiter that appears most often outside quotes in the first 30 lines.
pub fn sniff_delimiter(text: &str) -> char {
    let head: Vec<&str> = text.lines().take(30).collect();
    let mut best = (',', 0usize);
    for d in [',', ';', '\t'] {
        let n: usize = head.iter().map(|l| count_outside_quotes(l, d)).sum();
        if n > best.1 {
            best = (d, n);
        }
    }
    best.0
}

/// The delimiter of a table of numbers, as a spreadsheet writes it. A character that is on every line the same number of times
/// is the delimiter, tried as semicolon, tab, comma: a file with decimal commas has more commas than semicolons, and a count
/// of characters would take it for a comma file. A table that no character divides evenly is left to `sniff_delimiter`.
pub fn sniff_table(text: &str) -> char {
    let lines: Vec<&str> = text.strip_prefix('\u{feff}').unwrap_or(text).lines().filter(|l| !l.trim().is_empty()).take(30).collect();
    // Before the comma, a semicolon that only the rows have at their end, and the header has not: it divides no cells there. A row
    // of decimal commas has as many commas as the next one.
    for (d, ends) in [(';', true), ('\t', true), (';', false), (',', true)] {
        let counts: Vec<usize> = lines.iter().map(|l| count_outside_quotes(if ends { l } else { l.trim_end().trim_end_matches(d) }, d)).collect();
        // A title line above the header has fewer cells: the lines that have any must be alike, and most lines must have some.
        let with: Vec<&usize> = counts.iter().filter(|n| **n > 0).collect();
        if let Some(first) = with.first() {
            if with.iter().all(|n| n == first) && with.len() * 2 > lines.len() {
                return d;
            }
        }
    }
    sniff_delimiter(text)
}

fn count_outside_quotes(line: &str, d: char) -> usize {
    let mut q = false;
    let mut n = 0;
    for c in line.chars() {
        if c == '"' {
            q = !q;
        } else if c == d && !q {
            n += 1;
        }
    }
    n
}

/// The rows of CSV text, one at a time, so that a large table need not be held as text.
pub struct Rows<'a> {
    chars: std::iter::Peekable<std::str::Chars<'a>>,
    delim: char,
    /// A cell with one comma and no point is a number with a decimal comma.
    point: bool,
}

impl Iterator for Rows<'_> {
    type Item = Vec<String>;

    fn next(&mut self) -> Option<Vec<String>> {
        let mut row = self.split()?;
        if self.point {
            for c in row.iter_mut() {
                let t = c.trim();
                if t.matches(',').count() == 1 && !t.contains('.') {
                    let point = t.replace(',', ".");
                    if point.parse::<f64>().is_ok() {
                        *c = point;
                    }
                }
            }
        }
        Some(row)
    }
}

impl Rows<'_> {
    fn split(&mut self) -> Option<Vec<String>> {
        let mut row: Vec<String> = Vec::new();
        let mut field = String::new();
        let mut in_quotes = false;
        let mut any = false;
        while let Some(c) = self.chars.next() {
            if in_quotes {
                if c == '"' {
                    if self.chars.peek() == Some(&'"') {
                        field.push('"');
                        self.chars.next();
                    } else {
                        in_quotes = false;
                    }
                } else {
                    field.push(c);
                }
                continue;
            }
            match c {
                '"' => {
                    in_quotes = true;
                    any = true;
                }
                '\r' => {}
                '\n' => {
                    row.push(std::mem::take(&mut field));
                    if any {
                        return Some(row);
                    }
                    row.clear();
                }
                c if c == self.delim => {
                    row.push(std::mem::take(&mut field));
                    any = true;
                }
                c => {
                    field.push(c);
                    any = true;
                }
            }
        }
        if any || !field.is_empty() {
            row.push(field);
            return Some(row);
        }
        None
    }
}

/// The rows of `text`, split at `delim`.
pub fn rows(text: &str, delim: char) -> Rows<'_> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    Rows { chars: text.chars().peekable(), delim, point: false }
}

/// The rows of [`read_table`], one at a time.
pub fn table_rows(text: &str) -> Rows<'_> {
    let d = sniff_table(text);
    Rows { point: d != ',', ..rows(text, d) }
}

/// The cells of one line, split at `delim` and trimmed, with decimal commas as in [`read_table`].
pub fn one_line(line: &str, delim: char) -> Vec<String> {
    let row = Rows { point: delim != ',', ..rows(line, delim) }.next().unwrap_or_default();
    row.iter().map(|c| c.trim().to_string()).collect()
}

/// Parse CSV text into rows of fields.
pub fn parse(text: &str, delim: char) -> Vec<Vec<String>> {
    rows(text, delim).collect()
}

/// How many columns a heading names: up to its last cell that is not blank.
pub fn width(row: &[String]) -> usize {
    row.iter().rposition(|c| !c.trim().is_empty()).map_or(0, |i| i + 1)
}

/// What a number behind the last column of the heading means.
pub const TORN: &str = "A comma inside a number does that, and then it is not known which column a number belongs to, so nothing was read from such a row.";

/// Whether a cell begins with a number, as what a comma leaves of one does: "90", "90 V", "-0.1", "7k", "000 pcs". A date, a
/// time of day, "2nd reading" and "1N4148" are words.
pub(crate) fn begins_with_a_number(cell: &str) -> bool {
    let t = cell.trim().trim_start_matches('±').trim_start();
    let n = crate::lab::number_len(t);
    if n == 0 || crate::lab::quantity(t).is_some() {
        return n > 0;
    }
    let rest = &t[n..];
    if let Some(r) = rest.strip_prefix(['-', '/', ':', '.']) {
        return !r.starts_with(|c: char| c.is_ascii_digit());
    }
    let glued: String = rest.chars().take_while(|c| c.is_alphabetic()).collect();
    !["st", "nd", "rd", "th"].contains(&glued.as_str()) && (glued.is_empty() || !rest[glued.len()..].starts_with(|c: char| c.is_ascii_digit()))
}

/// Whether the last column that a heading names is one for words, such as Note.
fn ends_in_words(heading: &[String]) -> bool {
    let last = heading[..width(heading)].last().map(|c| c.trim().to_lowercase()).unwrap_or_default();
    ["note", "remark", "comment", "event", "description", "status"].iter().any(|w| last.contains(w))
}

/// Whether a cell is a date or a time of day: "2026-12-24", "24.12.2026 14:05", "14:05:33".
fn is_time(cell: &str) -> bool {
    let b = cell.trim().as_bytes();
    let between = |signs: &str| b.windows(3).any(|w| w[0].is_ascii_digit() && signs.as_bytes().contains(&w[1]) && w[2].is_ascii_digit());
    !begins_with_a_number(cell) && (between(":") || b.first().is_some_and(u8::is_ascii_digit) && between("-/."))
}

/// What the last column of a table holds, as far as it tells a row whose cells were moved.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Last {
    /// Numbers, or nothing that is known.
    Any,
    /// Words, units, dates or times: a number has no place in it.
    Words,
    /// This one word: a number in it was moved there when the word stands behind it.
    Same(String),
}

impl Last {
    /// Told by the `heading`, if there is one, and by what the `rows` with all of the `wide` columns hold in the last of them.
    pub(crate) fn of(heading: Option<&[String]>, wide: usize, rows: &[Vec<String>]) -> Last {
        if heading.is_some_and(ends_in_words) {
            return Last::Words;
        }
        let Some(at) = wide.checked_sub(1) else { return Last::Any };
        let name = heading.and_then(|h| h.get(at)).map_or(String::new(), |c| c.trim().to_lowercase());
        let (units, times) = (["unit", "units"].contains(&name.as_str()), name.contains("date") || name.contains("time"));
        let there: Vec<&str> = rows.iter().filter(|r| width(r) == wide).map(|r| r[at].trim()).collect();
        let words: Vec<&str> = there.iter().copied().filter(|c| !begins_with_a_number(c)).collect();
        let Some(one) = words.first() else {
            // No row fits, or each has a number there. Seconds since 1970 are a time too: what was moved out has to look like one.
            let out = units || times && rows.iter().any(|r| r.iter().skip(wide).any(|c| is_time(c)));
            return if there.is_empty() && out { Last::Words } else { Last::Any };
        };
        if words.len() * 2 <= there.len() {
            return Last::Any;
        }
        if units || times || words.iter().all(|c| crate::scope::unit(c).is_some()) || words.iter().all(|c| is_time(c)) {
            Last::Words
        } else if one.contains(char::is_alphabetic) && words.iter().all(|c| c == one) {
            Last::Same(one.to_string())
        } else {
            Last::Any
        }
    }
}

/// Whether a comma inside a number moved the cells of a row: one behind the last of the `width` columns begins with a number.
/// Other words there are a remark, and the row stays. When the `last` column is one for words, units or times, a number in it
/// with something behind it says the same: "OUT,3,90,ok" under Net, Measured and Note, and "0.1,3,900,mV" under Time, CH1 and Unit.
pub(crate) fn moved(row: &[String], width: usize, last: &Last) -> bool {
    let Some(further) = row.get(width..) else { return false };
    let out = match last {
        Last::Any => false,
        Last::Words => further.iter().any(|c| !c.trim().is_empty()),
        Last::Same(word) => further.iter().any(|c| c.trim() == word.as_str()),
    };
    further.iter().any(|c| begins_with_a_number(c)) || out && width > 0 && begins_with_a_number(&row[width - 1])
}

/// A row in words for a person: "(OUT, 3, 90) has 3 cells, and the heading names 2".
pub(crate) fn too_wide(row: &[String], width: usize) -> String {
    let cells = self::width(row);
    let text = row[..cells].iter().map(|c| c.trim()).collect::<Vec<_>>().join(", ");
    let cut = if text.chars().count() > 80 { format!("{}...", text.chars().take(80).collect::<String>()) } else { text };
    format!("({cut}) has {cells} cells, and the heading names {width}")
}

/// A row with a number behind the last of the `width` columns that the heading names, as [`too_wide`] says it. None when the row
/// fits. Blank cells there, as behind a separator at the end of each row, and a remark in words change nothing.
pub fn torn(row: &[String], width: usize) -> Option<String> {
    moved(row, width, &Last::Any).then(|| too_wide(row, width))
}

/// [`torn`], with what the `last` column of the heading holds.
pub(crate) fn torn_under(heading: &[String], row: &[String], last: &Last) -> Option<String> {
    let wide = width(heading);
    moved(row, wide, last).then(|| too_wide(row, wide))
}

/// The largest capture or table that is read: all of its numbers have to go into the memory.
pub const LARGEST_CAPTURE: u64 = 2 << 30;

/// Read and parse a file, sniffing the delimiter.
pub fn read_file(path: &Path) -> Result<Vec<Vec<String>>, String> {
    let bytes = quarter_report::read_file(path, LARGEST_CAPTURE).map_err(|e| format!("{}: {e}", path.display()))?;
    let text = String::from_utf8_lossy(&bytes);
    Ok(parse(&text, sniff_delimiter(&text)))
}

/// Read text already in memory.
pub fn read_text(text: &str) -> Vec<Vec<String>> {
    let mut d = sniff_delimiter(text);
    // A header of semicolons with no comma says it, however many commas the lists of parts below it hold.
    let head = text.lines().find(|l| count_outside_quotes(l, ',') + count_outside_quotes(l, ';') > 0);
    if d == ',' && head.is_some_and(|l| count_outside_quotes(l, ',') == 0) && sniff_table(text) == ';' {
        d = ';';
    }
    parse(text, d)
}

/// A table of numbers, such as a capture: split as [`sniff_table`] finds it, and in a file that is not split at commas, a
/// decimal comma is read as a point: "0,5" is 0.5 and "-1,5E-03" is -0.0015. A cell with a point and a comma, or two
/// commas, is no number in either way, and stays as it is.
pub fn read_table(text: &str) -> Vec<Vec<String>> {
    table_rows(text).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_row_is_torn_by_a_filled_cell_behind_the_heading_and_by_no_blank_one() {
        let of = |line: &str| torn(&one_line(line, ','), width(&one_line("Net,Measured (V),", ',')));
        assert_eq!(of("OUT,3,90").as_deref(), Some("(OUT, 3, 90) has 3 cells, and the heading names 2"));
        for good in ["OUT,3.9", "OUT,3.9,", "OUT,3.9,, ,", "OUT,", "OUT", ""] {
            assert_eq!(of(good), None, "{good}");
        }
    }

    /// What a comma leaves of a number begins with a number. A date, a time, a counted word and the name of a part are words.
    #[test]
    fn a_remark_behind_the_last_column_tears_no_row() {
        let of = |line: &str| torn(&one_line(line, ','), 2);
        for bad in ["OUT,3,90", "OUT,3,90 V", "OUT,3,-2", "OUT,3,9e-1", "OUT,3,4k7", "OUT,3,000 pcs", "OUT,3,50 %", "OUT,3,90 V measured twice", "OUT,3,90,0.1 V,ok", "OUT,3.9,ok,5"] {
            assert!(of(bad).is_some(), "{bad}");
        }
        for good in ["OUT,3.9,checked by Ana", "OUT,3.9,power on,again", "OUT,3.9,2026-12-24", "OUT,3.9,24.12.2026", "OUT,3.9,12/24/2026", "OUT,3.9,14:05", "OUT,3.9,2nd reading", "OUT,3.9,1N4148", "OUT,3.9,x10", "OUT,3.9,-"] {
            assert_eq!(of(good), None, "{good}");
        }
    }

    /// What the last column holds is told by its name and by the rows that fit, and not by one of them that has a number there.
    #[test]
    fn the_last_column_is_told_by_the_rows_that_fit() {
        let of = |lines: &[&str]| {
            let rows: Vec<Vec<String>> = lines.iter().map(|l| one_line(l, ',')).collect();
            Last::of(Some(rows[0].as_slice()), width(&rows[0]), &rows[1..])
        };
        for lines in [&["t,V,Einheit", "0,3.3,V", "1,3300,mV"][..], &["t,V,Uhr", "0,3.3,14:05:01", "1,3.3,14:05:02", "2,3,900"], &["t,V,Unit", "0,3,900,LSB"], &["t,V,Date", "0,3,900,24.12.2026"], &["t,V,Note", "0,3.3,5"]] {
            assert_eq!(of(lines), Last::Words, "{lines:?}");
        }
        assert_eq!(of(&["t,V,Probe", "0,3.3,TP3", "1,3.3,TP3"]), Last::Same("TP3".into()));
        for lines in [&["t,V,I (A)", "0,3.3,0.1", "1,3.3,OL"][..], &["Net,Sim,Measured", "A,3.3,-", "B,3.3,-"], &["t,V,Timestamp", "0,3.3,1766577900,power on"], &["t,V,Tester", "0,3.3,Ana", "1,3.3,Ben"], &["t,V"], &[""]] {
            assert_eq!(of(lines), Last::Any, "{lines:?}");
        }
    }

    #[test]
    fn quotes_crlf_and_bom() {
        let rows = read_text("\u{feff}\"Ref\",\"Value\"\r\n\"C1, C2\",\"100nF\"\r\n\r\n\"say \"\"hi\"\"\",x\r\n");
        assert_eq!(rows, vec![vec!["Ref", "Value"], vec!["C1, C2", "100nF"], vec!["say \"hi\"", "x"]]);
    }

    #[test]
    fn sniffs_semicolon_and_tab() {
        assert_eq!(sniff_delimiter("a;b;c\n1;2;3\n"), ';');
        assert_eq!(sniff_delimiter("a\tb\n1\t2\n"), '\t');
        assert_eq!(sniff_delimiter("\"a;b\",c\n"), ',');
    }

    #[test]
    fn a_table_with_decimal_commas_is_split_at_its_semicolons() {
        let semi = "t;V;I\n0,1;1,5;0,25\n0,2;1,6;0,26\n0,3;1,7;0,27\n";
        assert_eq!(sniff_delimiter(semi), ',', "a count of characters is fooled");
        assert_eq!(sniff_table(semi), ';');
        assert_eq!(sniff_table(&semi.replace(';', "\t")), '\t');
        assert_eq!(sniff_table("t,V\n0.1,1.5\n0.2,1.6\n"), ',');
        // A line of text above the header does not decide it.
        assert_eq!(sniff_table("Made up\nt;V\n0,1;1,5\n0,2;1,6\n"), ';');
        assert_eq!(sniff_table("one column\n1\n2\n"), ',');
        // Only the rows end in a semicolon. Each has two commas, and the header has none.
        assert_eq!(sniff_table("t;V\n0,001;1,5;\n0,002;1,6;\n0,003;1,7;\n"), ';');
        // One in a remark divides nothing.
        assert_eq!(sniff_table("t,V,Note\n0.1,1.5,a; b\n0.2,1.6,\n0.3,1.7,\n"), ',');
    }

    #[test]
    fn trailing_line_without_newline() {
        assert_eq!(read_text("a,b\n1,"), vec![vec!["a", "b"], vec!["1", ""]]);
    }
}
