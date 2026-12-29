//! The title lines that a logger or a receiver writes above the heading of its table: who measured, with what, when.

use quarter_report::gaps;

/// How far down a heading is looked for.
const MOST: usize = 200;

/// The heading of a table, by itself found below its title lines.
pub struct Found<'a> {
    /// The line of the heading, counted from 1.
    pub line: usize,
    /// The lines above it.
    pub titles: Vec<&'a str>,
    /// The text from the heading on.
    pub text: &'a str,
}

/// The text of an export. One that is not UTF-8 is read byte for byte as Latin-1, where many instruments write ° and µ.
pub fn text(bytes: &[u8]) -> String {
    std::str::from_utf8(bytes).map_or_else(|_| bytes.iter().map(|b| char::from(*b)).collect(), str::to_string)
}

/// The first line of `text` whose cells `is` says to be the heading, in the first 200 lines. Samples above it are refused: a file
/// with two tables would lose the first one without a word.
pub fn heading<'a>(text: &'a str, is: impl Fn(&[String]) -> bool) -> Result<Option<Found<'a>>, String> {
    let (mut titles, mut from): (Vec<&str>, usize) = (vec![], 0);
    for line in text.split_inclusive('\n').take(MOST) {
        for d in [';', '\t', ','] {
            if !is(&crate::csv::one_line(line, d)) {
                continue;
            }
            if let Some(i) = titles.iter().position(|t| samples(&crate::csv::one_line(t, d))) {
                return Err(format!("line {} has numbers like a sample, and is above the heading in line {}. Put each table in a file of its own", i + 1, titles.len() + 1));
            }
            return Ok(Some(Found { line: titles.len() + 1, titles, text: &text[from..] }));
        }
        from += line.len();
        titles.push(line.trim());
    }
    Ok(None)
}

/// A time, a date or a number in the first cell and a number beside it, or a clock in the second cell and a number after it.
/// `Interval (s),10` and `Start,24.12.2026 10:00` are titles.
fn samples(cells: &[String]) -> bool {
    let number = |c: &String| c.parse::<f64>().is_ok();
    let time = |c: &str| gaps::times(&[c]).is_ok();
    let Some((first, rest)) = cells.split_first() else { return false };
    if !first.is_empty() && (time(first) || time(&format!("{first} 0:00"))) && rest.iter().any(number) {
        return true;
    }
    // "23 Dec 2026,10:00:00,110": a date in words has its clock beside it.
    matches!(rest, [clock, value, ..] if clock.contains(':') && time(clock) && number(value))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_byte_of_latin_1_is_its_letter() {
        assert_eq!((text(b"dB\xb5V"), text("dBµV, 25 °C".as_bytes())), ("dBµV".to_string(), "dBµV, 25 °C".to_string()));
    }

    #[test]
    fn a_heading_is_found_below_the_titles_and_samples_above_it_are_refused() {
        let is = |c: &[String]| c.iter().any(|c| c == "U1") && c.iter().any(|c| c == "U2");
        let f = heading("Logger, no 7\r\nInterval (s);10\r\n\r\nTime;U1;U2\r\n0;1,5;2\r\n", is).unwrap().expect("a heading");
        assert_eq!((f.line, f.titles, f.text), (4, vec!["Logger, no 7", "Interval (s);10", ""], "Time;U1;U2\r\n0;1,5;2\r\n"));
        assert_eq!(heading("Time,U1,U2\n0,1,2\n", is).unwrap().expect("a heading").line, 1);
        assert!(heading("Time,U1\n0,1\n", is).unwrap().is_none());
        for above in ["0;1,5;2", "10:00:05;90", "24.12.2026 10:00;90", "2026-12-23;10:00:00;110", "2026-12-23;110", "23 Dec 2026;10:00:00;110", "1;24.12.2026 10:00;110"] {
            assert!(heading(&format!("Title\n{above}\nTime;U1;U2\n0;1;2\n"), is).is_err_and(|e| e.starts_with("line 2 ")), "{above}");
        }
        for title in ["Start;24.12.2026 10:00", "Start;2026-12-24;10:00", "Span;0.15;30;MHz", ";5", "2026-12-23;Lab 2"] {
            assert!(heading(&format!("Title\n{title}\nTime;U1;U2\n0;1;2\n"), is).is_ok_and(|f| f.is_some()), "{title}");
        }
    }
}
