//! The lab table: what was worked out by hand, what the simulator says and what the meter showed, with how far
//! apart they are. It is kept as a CSV file beside the drawing, so a spreadsheet and Git can read it.

use std::path::{Path, PathBuf};

use quarter_report::Answer;
use quarter_spice::parse_number;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Row {
    /// "V(out)", as the simulator names it.
    pub what: String,
    pub hand: String,
    pub measured: String,
    /// What the simulator said, when the person kept it. Empty: the page works it out again from the drawing.
    pub simulated: String,
    /// How far the meter may be off, as written on its data sheet: "0.5 % + 2 d", "0.02 V".
    pub meter: String,
    /// The cells of the columns that are not ours, such as Notes from a spreadsheet, in the order of [`Table::other`], and behind
    /// them those that stand under no name.
    pub other: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Table {
    pub rows: Vec<Row>,
    /// The names of the columns of the file that are not ours. They are kept and written back.
    pub other: Vec<String>,
    /// Rows of the file without a quantity, as they were. They are kept and written back below the others.
    pub loose: Vec<Vec<String>>,
    /// Rows that a comma inside a number made too long, by their quantity, and why nothing of them was read. They are kept among
    /// the loose ones, as they were.
    pub torn: Vec<(String, String)>,
}

/// "filter.asc" has "filter.lab.csv".
pub fn beside(drawing: &Path) -> PathBuf {
    drawing.with_extension("lab.csv")
}

fn cell(s: &str) -> String {
    if s.contains([',', '"', '\n']) { format!("\"{}\"", s.replace('"', "\"\"")) } else { s.to_string() }
}

impl Table {
    /// Reads a table. A file of three columns (quantity, by hand, measured) is read as it always was, by place when the names
    /// are not ours. A file with a header that names "Simulated" or "Meter ±" is read by those names, in any order, and a column
    /// that it does not name is empty: it is never taken from a place, since a place may be the simulator's own number, and the
    /// meter would then be held against a copy of it.
    pub fn parse(text: &str) -> Table {
        let rows = crate::csv::read_text(text);
        let get = |r: &[String], i: Option<usize>| i.and_then(|i| r.get(i)).map(|c| c.trim().to_string()).unwrap_or_default();
        let head: Vec<String> = rows.first().map(|h| h.iter().map(|c| c.trim().to_lowercase()).collect()).unwrap_or_default();
        // What the meter showed: "Measured", "Measurement", "Meter reading", "Reading". Its error is "Meter ±", "Meter error", "Meter".
        let reading = |h: &str| h.starts_with("measured") || h.starts_with("measurement") || h.contains("reading");
        let at = |f: &dyn Fn(&str) -> bool| head.iter().position(|h| f(h));
        let sim = at(&|h| h.contains("simulat"));
        let meter = at(&|h| !reading(h) && (h.starts_with("meter") || h.contains('±') || (h.contains("meter") && ["error", "accuracy", "uncertainty", "tol"].iter().any(|w| h.contains(w)))));
        let (what, hand, measured) = (at(&|h| h.contains("quantity")), at(&|h| h.contains("hand")), at(&reading));
        let wide = sim.is_some() || meter.is_some();
        let named = [what, hand, measured, sim, meter];
        let free = |i: usize| (i < head.len() && !named.contains(&Some(i))).then_some(i);
        let (what, hand, measured) = (what.or(free(0)), hand.or(if wide { None } else { free(1) }), measured.or(if wide { None } else { free(2) }));
        // What is not ours is kept as it was: the columns, and the rows without a quantity.
        let ours = [what, hand, measured, sim, meter];
        let others: Vec<usize> = (0..head.len()).filter(|i| !ours.contains(&Some(*i))).collect();
        let raw = |r: &[String], i: usize| r.get(i).cloned().unwrap_or_default();
        let named = rows.first().cloned().unwrap_or_default();
        let kind = crate::csv::Last::of(Some(named.as_slice()), crate::csv::width(&named), rows.get(1..).unwrap_or_default());
        let (kept, loose): (Vec<&Vec<String>>, Vec<&Vec<String>>) = rows.iter().skip(1).partition(|r| !get(r, what).is_empty() && crate::csv::torn_under(&named, r, &kind).is_none());
        let torn = loose.iter().filter(|r| !get(r, what).is_empty()).filter_map(|r| crate::csv::torn_under(&named, r, &kind).map(|row| (get(r, what), format!("The row {row}. {}", crate::csv::TORN)))).collect();
        Table {
            rows: kept.iter().map(|r| Row { what: get(r, what), hand: get(r, hand), measured: get(r, measured), simulated: get(r, sim), meter: get(r, meter), other: others.iter().map(|i| raw(r, *i)).chain(r.iter().take(crate::csv::width(r)).skip(head.len()).cloned()).collect() }).collect(),
            other: others.iter().map(|i| rows[0][*i].trim().to_string()).collect(),
            loose: loose.into_iter().cloned().collect(),
            torn,
        }
    }

    /// A table that has no simulated number and no meter error is written as the three columns it always was.
    pub fn write(&self) -> String {
        let wide = self.rows.iter().any(|r| !r.simulated.is_empty() || !r.meter.is_empty());
        let mut o = if wide { "Quantity,By hand,Measured,Simulated,Meter ±" } else { "Quantity,By hand,Measured" }.to_string();
        for h in &self.other {
            o += &format!(",{}", cell(h));
        }
        o += "\n";
        let others = |o: &mut String, cells: &[String]| (0..self.other.len().max(cells.len())).for_each(|i| *o += &format!(",{}", cell(cells.get(i).map_or("", String::as_str))));
        for r in &self.rows {
            o += &format!("{},{},{}", cell(&r.what), cell(&r.hand), cell(&r.measured));
            if wide {
                o += &format!(",{},{}", cell(&r.simulated), cell(&r.meter));
            }
            others(&mut o, &r.other);
            o += "\n";
        }
        // A row without a quantity is written as it was read, under the columns it stood under, as far as there are some. One with
        // a number behind the last column keeps one behind the last of this header, or it would be read as a good row the next time.
        let named = self.other.len() + if wide { 5 } else { 3 };
        for r in &self.loose {
            let mut r = r.clone();
            if self.torn.iter().any(|(what, _)| r.iter().any(|c| c.trim() == what)) {
                let last = r.iter().rposition(|c| crate::csv::begins_with_a_number(c)).unwrap_or(0);
                (last..named).for_each(|_| r.insert(last, String::new()));
            }
            o += &r.iter().map(|c| cell(c)).collect::<Vec<_>>().join(",");
            o += "\n";
        }
        o
    }

    /// Whether this table may be written over the file beside the drawing. `now` is what is in that file, `was` what was read
    /// from it when the drawing was opened. Ok(false): nothing to write. A file that another program changed, or that was
    /// never read here, such as the lab file of another drawing saved under the same name, is never written over.
    pub fn may_write(&self, now: Option<&str>, was: Option<&str>) -> Result<bool, String> {
        let text = self.write();
        match now {
            Some(n) if n == text => Ok(false),
            None if self.rows.is_empty() && self.loose.is_empty() => Ok(false),
            None => Ok(true),
            Some(n) if was == Some(n) => Ok(true),
            Some(_) if was.is_none() => Err("A lab table is already there, and it was not read here: it was kept as it is, and this one was not written over it. Open the drawing again to see that table.".into()),
            Some(_) => Err("The lab table was changed by another program after it was read: it was kept as it is, and the values typed here were not written. Open the drawing again to load it.".into()),
        }
    }
}

/// The prefixes as a meter and a lab handout write them: M is mega, m is milli. (The simulator's reader takes M as milli and
/// MEG as mega, which turns "2.2 MΩ" into 2.2 mΩ.)
fn prefix(c: char) -> Option<f64> {
    Some(match c { 'k' | 'K' => 1e3, 'M' => 1e6, 'G' => 1e9, 'm' => 1e-3, 'u' | 'µ' | 'μ' => 1e-6, 'n' => 1e-9, 'p' => 1e-12, _ => return None })
}

/// Units as they stand after a number. A bare "T" is tesla and "F" is farad, never tera and femto.
const UNITS: [&str; 24] = ["volts", "volt", "amps", "amp", "ohms", "ohm", "hertz", "hz", "farads", "farad", "henries", "henry", "seconds", "second", "sec", "tesla", "v", "a", "ω", "s", "f", "h", "t", "w"];

/// The prefix and the unit of what follows a number: "mA" is (0.001, "a"), "MΩ" is (1e6, "ω"), "amps" is (1, "amps").
fn prefix_and_unit(rest: &str) -> Option<(f64, String)> {
    let low = rest.to_lowercase();
    if UNITS.contains(&low.as_str()) {
        return Some((1., low));
    }
    let mut chars = rest.chars();
    let k = prefix(chars.next()?)?;
    let tail = chars.as_str().to_lowercase();
    if tail.is_empty() {
        return Some((k, String::new()));
    }
    UNITS.contains(&tail.as_str()).then_some((k, tail))
}

/// The length of the number a text begins with: a sign, digits, a point, an exponent.
pub(crate) fn number_len(t: &str) -> usize {
    let b = t.as_bytes();
    let mut i = 0;
    if matches!(b.first(), Some(b'+' | b'-')) {
        i += 1;
    }
    let digits = |mut i: usize| { while b.get(i).is_some_and(u8::is_ascii_digit) { i += 1; } i };
    let after_int = digits(i);
    let mut j = after_int;
    if b.get(j) == Some(&b'.') {
        j = digits(j + 1);
    }
    if j == i || (j == i + 1 && b.get(i) == Some(&b'.')) {
        return 0;
    }
    if matches!(b.get(j), Some(b'e' | b'E')) {
        let k = if matches!(b.get(j + 1), Some(b'+' | b'-')) { j + 2 } else { j + 1 };
        if b.get(k).is_some_and(u8::is_ascii_digit) {
            j = digits(k);
        }
    }
    j
}

/// The number in a text and what follows it: "2.2 MΩ" is (2.2, "MΩ").
fn split_number(text: &str) -> Option<(f64, String)> {
    let t: String = text.split_whitespace().collect();
    let end = number_len(&t);
    (end > 0).then(|| (t[..end].parse::<f64>().ok(), t[end..].to_string())).and_then(|(v, rest)| Some((v?, rest)))
}

/// Reads what a person typed: "4.7k", "3.3 V", "12 mA", "2.2 MΩ", "3 amps". Prefixes are a meter's (M is mega, m is milli),
/// and a unit does not change the number. `None` is empty or not a number.
pub fn number(text: &str) -> Option<f64> {
    let t: String = text.split_whitespace().collect();
    if let Some((v, rest)) = split_number(&t) {
        if rest.is_empty() {
            return Some(v);
        }
        if let Some((k, _)) = prefix_and_unit(&rest) {
            return Some(v * k);
        }
    }
    // "4k7", "2M2", "2R2": the letter stands for the point. As on a meter, M is mega and m is milli (audit M1: the
    // simulator's reader below would take "2M2" as 2.2 milli).
    if let Some(v) = letter_for_point(&t) {
        return Some(v);
    }
    // "5meg", "1mil": the simulator's own spellings.
    parse_number(&t)
}

/// A word that is a value and nothing more: "4k7", "10R", "100nF", with the unit that it names. None for "1N4148", which begins
/// with a number and is a name.
pub(crate) fn quantity(word: &str) -> Option<(f64, Option<&'static str>)> {
    // "10R" is how a value in ohms is written on a schematic.
    let t = match word.strip_suffix(['R', 'r']) {
        Some(n) if n.ends_with(|c: char| c.is_ascii_digit()) => format!("{n}Ω"),
        _ => word.to_string(),
    };
    let (v, rest) = split_number(&t)?;
    let whole = if rest.is_empty() { Some(v) } else { prefix_and_unit(&rest).map(|(k, _)| v * k) };
    Some((whole.or_else(|| letter_for_point(&t))?, unit_name(&t)))
}

/// "4k7" is 4.7e3, "2M2" 2.2e6, "2R2" 2.2, "4m7" 4.7e-3, "1u5F" 1.5e-6. Digits, one prefix letter, digits, and then only a
/// unit's letters. None for anything else.
fn letter_for_point(t: &str) -> Option<f64> {
    let b: Vec<char> = t.chars().collect();
    let first = b.iter().take_while(|c| c.is_ascii_digit()).count();
    let scale = match b.get(first)? {
        'p' => 1e-12,
        'n' => 1e-9,
        'u' | 'µ' | 'μ' => 1e-6,
        'm' => 1e-3,
        'R' | 'r' => 1.,
        'k' | 'K' => 1e3,
        'M' => 1e6,
        'G' => 1e9,
        _ => return None,
    };
    let after: String = b[first + 1..].iter().take_while(|c| c.is_ascii_digit()).collect();
    let rest: String = b[first + 1 + after.len()..].iter().collect();
    if first == 0 || after.is_empty() || !rest.chars().all(|c| c.is_alphabetic() || c == 'Ω') {
        return None;
    }
    let whole: String = b[..first].iter().collect();
    format!("{whole}.{after}").parse::<f64>().ok().map(|v| v * scale)
}

/// The unit a text names after its number, in capitals as the lab writes it: "12.5 mA" and "0.02 A" are "A". `None` when
/// it names none, as "5m" and "3.30".
pub fn unit_name(text: &str) -> Option<&'static str> {
    let (_, rest) = split_number(text)?;
    let (_, unit) = prefix_and_unit(&rest)?;
    Some(match unit.as_str() {
        "" => return None,
        "v" | "volt" | "volts" => "V",
        "a" | "amp" | "amps" => "A",
        "ω" | "ohm" | "ohms" => "Ω",
        "hz" | "hertz" => "Hz",
        "f" | "farad" | "farads" => "F",
        "h" | "henry" | "henries" => "H",
        "s" | "sec" | "second" | "seconds" => "s",
        "t" | "tesla" => "T",
        _ => "W",
    })
}

/// How far `found` is from `expected`, in percent of what was expected. `None` when one is missing, or zero is
/// expected: a percentage of nothing says nothing.
pub fn off(found: Option<f64>, expected: Option<f64>) -> Option<f64> {
    let (f, e) = (found?, expected?);
    (e != 0.).then(|| (f - e) / e.abs() * 100.)
}

/// How far a meter may be off for one reading, in the unit of the reading. `meter` is written as on a data sheet, terms
/// joined by "+" or "±", with or without a bracket: "0.5 %" of the reading ("% rdg", "% of reading" say the same), "2 d" or
/// "2 digits" of the last place of the reading as it was typed, and a plain quantity with its unit such as "0.02 V" or "5m".
///
/// A bare number with no unit stands for counts of the last place when a percent came before it, as the data sheets of
/// Fluke and UNI-T write "0.5 % + 2". A bare number alone is no volts or amperes and is not guessed. The unit of a plain
/// quantity has to be the unit of the reading. `None` when it says nothing, or is not understood: a meter error is never
/// guessed.
pub fn plus_minus(meter: &str, reading: &str) -> Option<f64> {
    let value = number(reading)?;
    let flat: String = meter.chars().map(|c| if matches!(c, '(' | ')' | '±') { '+' } else { c }).collect();
    let flat = flat.replace("+/-", "+").replace("+-", "+");
    let mut total = 0.;
    let mut terms = 0;
    let mut percent = false;
    for term in flat.split('+').map(str::trim).filter(|t| !t.is_empty()) {
        let words: Vec<&str> = term.split_whitespace().collect();
        let low = term.to_lowercase();
        let t = if let Some(n) = low.split('%').next().filter(|_| low.contains('%') && ["", "rdg", "rd", "reading", "of reading", "of rdg", "of rd", "of value", "of the reading"].contains(&low.split_once('%').map_or("", |x| x.1).trim())) {
            percent = true;
            number(n)? / 100. * value.abs()
        } else if let Some(n) = counts(&low, &words) {
            number(&n)? * last_place(reading)?
        } else if split_number(term).is_some_and(|(_, rest)| rest.is_empty()) {
            // A bare number: counts, and only after a percent.
            if !percent {
                return None;
            }
            number(term)? * last_place(reading)?
        } else {
            // A quantity: its unit is the unit of the reading, or it names none and the reading names none either.
            let (_, rest) = split_number(term)?;
            prefix_and_unit(&rest)?;
            match (unit_name(term), unit_name(reading)) {
                (Some(a), Some(b)) if a != b => return None,
                (None, Some(_)) => return None,
                _ => number(term)?,
            }
        };
        if !t.is_finite() || t < 0. {
            return None;
        }
        total += t;
        terms += 1;
    }
    (terms > 0).then_some(total)
}

/// "2 d", "2 digits", "2d", "3 counts": the number of counts, as text.
fn counts(low: &str, words: &[&str]) -> Option<String> {
    const WORDS: [&str; 8] = ["d", "dgt", "dgts", "digit", "digits", "count", "counts", "lsd"];
    if words.len() > 1 && WORDS.contains(&words[words.len() - 1].to_lowercase().as_str()) {
        return Some(words[..words.len() - 1].join(""));
    }
    let glued = WORDS.iter().filter_map(|w| low.strip_suffix(w)).find(|n| split_number(n).is_some_and(|(_, r)| r.is_empty()))?;
    Some(glued.to_string())
}

/// The size of the last digit of a number as it was typed: "3.30 V" is 0.01, "4k7" has none we can tell.
fn last_place(reading: &str) -> Option<f64> {
    let digits: String = reading.trim().chars().take_while(|c| c.is_ascii_digit() || matches!(c, '.' | '-' | '+' | 'e' | 'E')).collect();
    let (mantissa, exp) = match digits.split_once(['e', 'E']) {
        Some((m, e)) => (m, e.parse::<i32>().ok()?),
        None => (digits.as_str(), 0),
    };
    let places = mantissa.split_once('.').map_or(0, |(_, f)| f.len()) as i32;
    // A prefix after the number ("3.30 m") moves the place with it.
    let rest = reading.trim()[digits.len()..].trim_start();
    let prefix = match rest.chars().next() { Some('k' | 'K') => 3, Some('M') => 6, Some('G') => 9, Some('m') => -3, Some('u' | 'µ' | 'μ') => -6, Some('n') => -9, Some('p') => -12, _ => 0 };
    // "4k7" and "2M2" put the prefix where the point would stand: the last digit is that many places below it.
    let tail: String = rest.chars().skip(1).collect();
    if !tail.is_empty() && tail.chars().all(|c| c.is_ascii_digit()) && !digits.is_empty() && exp == 0 && !mantissa.contains('.') && matches!(rest.chars().next(), Some('k' | 'K' | 'M' | 'G' | 'm' | 'u' | 'µ' | 'μ' | 'n' | 'p' | 'R' | 'r')) {
        return Some(10f64.powi(prefix - tail.len() as i32));
    }
    (!mantissa.is_empty()).then(|| 10f64.powi(prefix + exp - places))
}

/// Whether what the meter shows is what was expected, within what the meter allows. Without an error to allow for, nobody
/// can say, and it is never held.
pub fn agrees(found: f64, expected: f64, err: Option<f64>) -> Answer {
    let Some(e) = err.filter(|e| e.is_finite() && *e > 0.) else {
        return Answer::NotChecked("No error of the meter was given, so nobody can say whether the two numbers agree. Write it in the Meter ± column, as on its data sheet.".into());
    };
    if !found.is_finite() || !expected.is_finite() {
        return Answer::NotChecked("A value is not a number.".into());
    }
    // A hair of room for the way a computer keeps 0.1.
    if (found - expected).abs() <= e * (1. + 1e-9) { Answer::Held } else { Answer::Crossed }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_letter_for_the_point_is_read_as_a_meter_reads_it() {
        let near = |a: Option<f64>, b: f64| a.is_some_and(|a| (a - b).abs() <= b.abs() * 1e-12);
        assert!(near(number("2M2"), 2.2e6), "{:?}", number("2M2"));
        assert!(near(number("4M7Ω"), 4.7e6));
        assert!(near(number("4k7"), 4.7e3));
        assert!(near(number("2R2"), 2.2));
        assert!(near(number("4m7"), 4.7e-3));
        assert!(near(number("1u5F"), 1.5e-6));
        assert!(near(number("2.2 MΩ"), 2.2e6), "the old ways still hold");
        assert!(near(number("12 mA"), 12e-3));
    }

    /// Audit H3, gate blocker 5: a Notes column and rows without a quantity were dropped on the next keystroke.
    #[test]
    fn what_is_not_ours_in_a_lab_file_is_kept() {
        let file = "Quantity,By hand,Measured,Notes\nV(out),3.33 V,3.30 V,\"probe on TP3, x10\"\n,,,checked by Ana\n";
        let mut t = Table::parse(file);
        assert_eq!((t.rows.len(), t.other.as_slice(), t.loose.len()), (1, ["Notes".to_string()].as_slice(), 1));
        assert_eq!(t.write(), file);
        t.rows[0].measured = "3.31 V".into();
        let again = Table::parse(&t.write());
        assert_eq!((again.rows[0].measured.as_str(), again.rows[0].other[0].as_str(), again.loose[0][3].as_str()), ("3.31 V", "probe on TP3, x10", "checked by Ana"));
    }

    /// QA V2: "5,90 V" typed for 5.90 V. The row is not read, and it stays such a row when the table is written with more columns
    /// than it had: with five of them, "90 V" would stand under Simulated.
    #[test]
    fn a_row_with_more_cells_than_the_header_is_named_and_stays_one() {
        let t = Table::parse("Quantity,By hand,Measured,Meter ±\nV(a),5 V,5.01 V,0.1 V\nV(out),5 V,5,90 V,0.1 V\nV(b),1 V,1.00 V,0.1 V,,\n");
        assert_eq!(t.rows.iter().map(|r| r.what.as_str()).collect::<Vec<_>>(), ["V(a)", "V(b)"]);
        assert!(t.torn.len() == 1 && t.torn[0].0 == "V(out)" && t.torn[0].1.contains("(V(out), 5 V, 5, 90 V, 0.1 V) has 5 cells, and the heading names 4"), "{:?}", t.torn);
        let again = Table::parse(&t.write());
        assert!(t.write().starts_with("Quantity,By hand,Measured,Simulated,Meter ±\n") && again.torn.len() == 1 && again.torn[0].0 == "V(out)", "{}", t.write());
        // With words behind it too: "0.1 V" is what stands behind the last column, and not the remark.
        let t = Table::parse("Quantity,By hand,Measured,Meter ±\nV(a),5 V,5.01 V,0.1 V\nV(out),5 V,5,90 V,0.1 V,ok\n");
        assert!(t.torn.len() == 1 && Table::parse(&t.write()).torn.len() == 1, "{}", t.write());
    }

    /// A remark that stands under no name is no part of a number: its row is read, and the remark is still there in the file.
    #[test]
    fn a_remark_under_no_name_is_kept() {
        let file = "Quantity,By hand,Measured\nV(out),5 V,5.00 V,checked by Ana\n";
        let mut t = Table::parse(file);
        assert!(t.torn.is_empty() && t.rows[0].measured == "5.00 V" && t.write() == file, "{}", t.write());
        t.rows[0].meter = "0.1 V".into();
        assert_eq!(t.write(), "Quantity,By hand,Measured,Simulated,Meter ±\nV(out),5 V,5.00 V,,0.1 V,checked by Ana\n");
    }

    /// Audit H3, gate blocker 5: an empty table of a new drawing saved over `filter.asc` wiped `filter.lab.csv`, and a file
    /// that a spreadsheet saved was written over.
    #[test]
    fn a_lab_file_that_was_not_read_here_or_changed_since_is_never_written_over() {
        let there = "Quantity,By hand,Measured\nV(out),3.33 V,3.30 V\n";
        let empty = Table::default();
        assert!(empty.may_write(Some(there), None).is_err(), "a new drawing saved under the name of another");
        let t = Table::parse(there);
        let mut typed = t.clone();
        typed.rows[0].measured = "3.29 V".into();
        assert_eq!(typed.may_write(Some(there), Some(there)), Ok(true));
        assert!(typed.may_write(Some("Quantity,By hand,Measured\nV(out),3.33 V,3.40 V\n"), Some(there)).is_err(), "changed by a spreadsheet");
        assert_eq!(t.may_write(Some(there), Some(there)), Ok(false));
        assert_eq!(empty.may_write(None, None), Ok(false));
        assert_eq!(typed.may_write(None, None), Ok(true));
    }

    /// Audit H4: "47.0 μA" with the Greek mu had the last place of 0.1 A, not 0.1 µA, so a reading 20 times off agreed.
    #[test]
    fn the_greek_mu_is_micro_for_the_last_place_too() {
        assert_eq!(last_place("47.0 μA"), last_place("47.0 µA"));
        assert!((last_place("47.0 μA").unwrap() - 1e-7).abs() < 1e-15);
    }

    #[test]
    fn the_table_is_a_csv_that_comes_back() {
        let t = Table { rows: vec![Row { what: "V(out)".into(), hand: "3.33 V".into(), ..Row::default() }, Row { what: "V(a,b)".into(), hand: "12 mA".into(), measured: "11.8m".into(), ..Row::default() }], ..Table::default() };
        assert_eq!(Table::parse(&t.write()), t);
        assert_eq!(beside(Path::new("/lab/filter.asc")), Path::new("/lab/filter.lab.csv"));
        assert_eq!(Table::parse(""), Table::default());
    }

    #[test]
    fn numbers_are_read_as_people_write_them() {
        assert_eq!((number("3.3 V"), number("12 mA"), number("4k7"), number(""), number("soon")), (Some(3.3), Some(0.012), Some(4700.), None, None));
        assert_eq!(off(Some(3.2), Some(3.3)).map(|v| (v * 100.).round()), Some(-303.));
        assert_eq!((off(None, Some(1.)), off(Some(1.), Some(0.))), (None, None));
        assert_eq!(off(Some(-1.1), Some(-1.)).map(f64::round), Some(-10.));
    }

    #[test]
    fn the_meter_error_is_read_as_on_a_data_sheet() {
        let near = |a: Option<f64>, b: f64| a.is_some_and(|a| (a - b).abs() < 1e-12);
        // 0.5 % of 3.30 V and two counts of 0.01 V.
        assert!(near(plus_minus("0.5 % + 2 digits", "3.30 V"), 0.0365), "{:?}", plus_minus("0.5 % + 2 digits", "3.30 V"));
        assert!(near(plus_minus("± 0.5 % ± 2 d", "3.30"), 0.0365));
        assert!(near(plus_minus("0.02 V", "3.3 V"), 0.02));
        assert!(near(plus_minus("5m", "3.3"), 0.005));
        // Counts of a millivolt reading are millivolts.
        assert!(near(plus_minus("1 d", "12.5 mA"), 0.0001));
        assert_eq!((plus_minus("", "3.3"), plus_minus("soon", "3.3"), plus_minus("1 %", "")), (None, None, None));
    }

    #[test]
    fn a_number_agrees_only_within_what_the_meter_allows() {
        let e = plus_minus("0.5 % + 2 digits", "3.30 V");
        assert_eq!(agrees(3.30, 3.33, e), Answer::Held);
        assert_eq!(agrees(3.20, 3.33, e), Answer::Crossed);
        // Without an error nothing is held, not even two numbers that are the same.
        assert!(matches!(agrees(3.33, 3.33, None), Answer::NotChecked(_)));
        assert!(matches!(agrees(3.33, 3.33, Some(0.)), Answer::NotChecked(_)));
    }

    #[test]
    fn an_old_table_of_three_columns_reads_and_writes_as_it_was() {
        let old = "Quantity,By hand,Measured\nV(out),3.33 V,3.30 V\n";
        let t = Table::parse(old);
        assert_eq!((t.rows[0].simulated.as_str(), t.rows[0].meter.as_str(), t.rows[0].measured.as_str()), ("", "", "3.30 V"));
        assert_eq!(t.write(), old);
        let wide = Table { rows: vec![Row { what: "V(out)".into(), hand: "3.33 V".into(), measured: "3.30 V".into(), simulated: "3.333 V".into(), meter: "0.5 % + 2 d".into(), ..Row::default() }], ..Table::default() };
        assert_eq!(Table::parse(&wide.write()), wide);
        // The columns are found by their names, in any order.
        assert_eq!(Table::parse("Quantity,Meter ±,Simulated,By hand,Measured\nV(a),1 %,5,4.9,5.1\n").rows[0], Row { what: "V(a)".into(), hand: "4.9".into(), measured: "5.1".into(), simulated: "5".into(), meter: "1 %".into(), ..Row::default() });
    }

    #[test]
    fn a_bare_count_is_counts_of_the_last_place_and_never_volts() {
        let near = |a: Option<f64>, b: f64| a.is_some_and(|a| (a - b).abs() < 1e-12);
        // Fluke and UNI-T write "0.5 % + 2" with no d: two counts of 0.01 V, not two volts.
        assert!(near(plus_minus("0.5 % + 2", "3.30 V"), 0.0365), "{:?}", plus_minus("0.5 % + 2", "3.30 V"));
        assert!(near(plus_minus("±(0.5%+2)", "3.30 V"), 0.0365), "{:?}", plus_minus("±(0.5%+2)", "3.30 V"));
        assert!(near(plus_minus("±(0.5% + 3)", "12.5 mA"), 0.00006250 + 0.0003), "{:?}", plus_minus("±(0.5% + 3)", "12.5 mA"));
        assert!(near(plus_minus("0.5 % rdg + 2 dgt", "3.30 V"), 0.0365));
        assert!(near(plus_minus("0.5 % of reading + 2 d", "3.30 V"), 0.0365));
        assert!(near(plus_minus("0.5%+2d", "3.30 V"), 0.0365));
        assert!(near(plus_minus("±0.5 % +/- 2 d", "3.30 V"), 0.0365));
        // A bare number alone has no unit: it is not guessed, so the row is not checked.
        assert_eq!(plus_minus("2", "3.30 V"), None);
        assert_eq!(plus_minus("2 + 0.5 %", "3.30 V"), None);
        // The unit of a plain quantity is the unit of the reading.
        assert_eq!(plus_minus("0.02 V", "12 mA"), None);
        assert_eq!(plus_minus("2 A", "3.30 V"), None);
        assert!(near(plus_minus("0.02 A", "12 mA"), 0.02));
        // And a glued unknown word is no number of volts.
        assert_eq!(plus_minus("2x", "3.30 V"), None);
        // The meter then does not agree with 5 V when it shows 3.30 V.
        assert_eq!(agrees(3.30, 5.0, plus_minus("0.5 % + 2", "3.30 V")), Answer::Crossed);
    }

    #[test]
    fn prefixes_are_a_meters_and_a_unit_changes_nothing() {
        assert_eq!((number("2.2 MΩ"), number("0.002 T"), number("3 amps"), number("1 F"), number("10 pF")), (Some(2.2e6), Some(0.002), Some(3.), Some(1.), Some(1e-11)));
        assert_eq!((number("5 mA"), number("5 kΩ"), number("4k7"), number("1.5e-3"), number("5meg")), (Some(0.005), Some(5000.), Some(4700.), Some(0.0015), Some(5e6)));
    }

    #[test]
    fn a_header_without_a_measured_column_borrows_no_other_column() {
        // No "Measured": column 2 is the simulator's number, and the meter must not be held against a copy of it.
        let t = Table::parse("Quantity,By hand,Simulated,Meter ±\nV(a),4.9,5.0,1 %\n");
        assert_eq!((t.rows[0].measured.as_str(), t.rows[0].simulated.as_str(), t.rows[0].meter.as_str()), ("", "5.0", "1 %"));
        // "Meter reading" is what the meter showed, and is not its error. "Reading" and "Measurement" name the reading too.
        let t = Table::parse("Quantity,By hand,Simulated,Meter reading,Meter ±\nV(a),4.9,5.0,5.2,1 %\n");
        assert_eq!((t.rows[0].measured.as_str(), t.rows[0].meter.as_str()), ("5.2", "1 %"));
        let t = Table::parse("Quantity,By hand,Simulated,Measurement,Meter error\nV(a),4.9,5.0,5.2,1 %\n");
        assert_eq!((t.rows[0].measured.as_str(), t.rows[0].meter.as_str()), ("5.2", "1 %"));
        // A wide table with no hand column has no hand number, and does not take the next column for it.
        let t = Table::parse("Quantity,Simulated,Measured,Meter ±\nV(a),5.0,5.2,1 %\n");
        assert_eq!((t.rows[0].hand.as_str(), t.rows[0].simulated.as_str()), ("", "5.0"));
        // Three columns with names of their own are still read by place, as they always were.
        let t = Table::parse("What,Calc,Meas\nV(a),4.9,5.1\n");
        assert_eq!((t.rows[0].hand.as_str(), t.rows[0].measured.as_str()), ("4.9", "5.1"));
    }

    #[test]
    fn the_last_place_of_4k7_is_not_a_thousand() {
        let near = |a: Option<f64>, b: f64| a.is_some_and(|a| (a - b).abs() < 1e-9);
        // "4k7" is 4.7 k: the 7 stands in the hundreds, so two counts are 200 ohms, and not 2000.
        assert!(near(plus_minus("2 d", "4k7"), 200.), "{:?}", plus_minus("2 d", "4k7"));
        assert!(near(plus_minus("2 d", "2M2"), 200_000.), "{:?}", plus_minus("2 d", "2M2"));
        assert!(near(plus_minus("2 d", "4.7k"), 200.), "{:?}", plus_minus("2 d", "4.7k"));
        assert!(near(plus_minus("2 d", "4.7 kΩ"), 200.));
    }

    #[test]
    fn a_column_of_percent_error_is_not_the_meters_error() {
        // "Percent error" is how far the reading was from the answer, and no data sheet.
        let t = Table::parse("Quantity,By hand,Measured,Percent error\nV(a),4.9,5.1,4 %\n");
        assert_eq!((t.rows[0].meter.as_str(), t.rows[0].measured.as_str()), ("", "5.1"));
        let t = Table::parse("Quantity,By hand,Measured,Multimeter accuracy\nV(a),4.9,5.1,1 %\n");
        assert_eq!(t.rows[0].meter, "1 %");
        let t = Table::parse("Quantity,By hand,Measured,Meter error\nV(a),4.9,5.1,1 %\n");
        assert_eq!(t.rows[0].meter, "1 %");
    }
}
