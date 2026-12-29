//! Component values as engineers write them: "10k", "10 kΩ", "4k7", "4R7", "100nF",
//! "0.1uF", "2.2µH", "1M", "1MEG". Two spellings of one value compare equal.
//! Note: "M" is mega and "m" is milli, as on schematics.

/// The value in base units, or None when the text is not a number (a part name, "DNP").
pub fn parse_eng(raw: &str) -> Option<f64> {
    let mut s: String = split(raw).0.chars().filter(|c| !c.is_whitespace()).collect();
    s = s.replace(['µ', 'μ'], "u");
    if s.is_empty() {
        return None;
    }
    for unit in ["ohms", "Ohms", "ohm", "Ohm", "Ω", "Hz", "F", "H", "V", "W", "A", "%"] {
        if let Some(rest) = s.strip_suffix(unit) {
            if !rest.is_empty() {
                s = rest.to_string();
                break;
            }
        }
    }
    if let Ok(v) = s.parse::<f64>() {
        return v.is_finite().then_some(v);
    }
    let lower = s.to_ascii_lowercase();
    if let Some(head) = lower.strip_suffix("meg") {
        return head.parse::<f64>().ok().map(|v| v * 1e6);
    }
    let (sign, body) = match s.strip_prefix('-') {
        Some(rest) => (-1.0, rest),
        None => (1.0, s.as_str()),
    };
    let pos = body.find(|c: char| !(c.is_ascii_digit() || c == '.'))?;
    let (head, tail) = body.split_at(pos);
    let mut it = tail.chars();
    let p = it.next()?;
    let rest: &str = it.as_str();
    let mult = match p {
        'p' => 1e-12,
        'n' => 1e-9,
        'u' => 1e-6,
        'm' => 1e-3,
        'R' | 'r' => 1.0,
        'k' | 'K' => 1e3,
        'M' => 1e6,
        'G' => 1e9,
        _ => return None,
    };
    if !rest.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    if !rest.is_empty() && head.contains('.') {
        return None;
    }
    let num = match (head.is_empty(), rest.is_empty()) {
        (true, true) => return None,
        (_, true) => head.to_string(),
        (true, false) => format!("0.{rest}"),
        (false, false) => format!("{head}.{rest}"),
    };
    num.parse::<f64>().ok().map(|v| sign * v * mult)
}

/// The value, and what follows it: "1k 5%" is "1k" and "5%", "10 kΩ 50V" is "10 kΩ" and "50V". A word that starts with
/// a letter belongs to the value ("10 kΩ"); one that starts with a digit is something more (audit M3: "1k 5%" was read
/// as 1k5).
fn split(raw: &str) -> (String, String) {
    let words: Vec<&str> = raw.split_whitespace().collect();
    let mut n = words.len().min(1);
    while n < words.len() && words[n].starts_with(|c: char| c.is_alphabetic() || c == 'Ω' || c == 'µ') && n < 2 {
        n += 1;
    }
    (words[..n].join(" "), words[n..].join(" "))
}

/// The unit a value names: "Ω" for any spelling of ohms, "F", "H", "V", "W", "A", "Hz", or "" for none.
fn unit_of(raw: &str) -> &'static str {
    let v: String = split(raw).0.chars().filter(|c| !c.is_whitespace()).collect();
    for (end, unit) in [("ohms", "Ω"), ("Ohms", "Ω"), ("ohm", "Ω"), ("Ohm", "Ω"), ("Ω", "Ω"), ("Hz", "Hz"), ("F", "F"), ("H", "H"), ("V", "V"), ("W", "W"), ("A", "A")] {
        if v.strip_suffix(end).is_some_and(|r| !r.is_empty()) {
            return unit;
        }
    }
    ""
}

/// True when two value cells mean the same value. Numbers compare by magnitude (relative 1e-9), by unit when both name
/// one ("10uF" is not "10uH"), and by what follows the value ("1k 5%" is not "1k 1%"). Anything else compares as text
/// with spaces collapsed.
pub fn same_value(a: &str, b: &str) -> bool {
    match (parse_eng(a), parse_eng(b)) {
        (Some(x), Some(y)) => {
            let scale = x.abs().max(y.abs());
            let (ua, ub) = (unit_of(a), unit_of(b));
            (x - y).abs() <= 1e-9 * scale.max(f64::MIN_POSITIVE) && (ua.is_empty() || ub.is_empty() || ua == ub) && collapse(&split(a).1) == collapse(&split(b).1)
        }
        _ => collapse(a) == collapse(b),
    }
}

fn collapse(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_of_unit_or_of_what_follows_is_a_real_change() {
        assert!(!same_value("10uF", "10uH"), "audit M3");
        assert!(!same_value("1k 5%", "1k5"), "audit M3");
        assert!(!same_value("1k 5%", "1k 1%"));
        assert!(same_value("10k", "10 kΩ"), "spellings of one value still agree");
        assert!(same_value("4k7", "4.7k"));
        assert!(same_value("100nF 50V", "0.1uF 50V"));
        assert_eq!(parse_eng("1k 5%"), Some(1000.));
        assert_eq!(parse_eng("10 kΩ"), Some(10_000.));
    }

    fn close(a: Option<f64>, b: f64) -> bool {
        a.map(|x| (x - b).abs() <= 1e-12 * b.abs().max(1.0)).unwrap_or(false)
    }

    #[test]
    fn parses_common_spellings() {
        assert!(close(parse_eng("10k"), 10e3));
        assert!(close(parse_eng("10 kΩ"), 10e3));
        assert!(close(parse_eng("4k7"), 4.7e3));
        assert!(close(parse_eng("4R7"), 4.7));
        assert!(close(parse_eng("0R"), 0.0));
        assert!(close(parse_eng("100nF"), 100e-9));
        assert!(close(parse_eng("0.1uF"), 100e-9));
        assert!(close(parse_eng("2.2µH"), 2.2e-6));
        assert!(close(parse_eng("1M"), 1e6));
        assert!(close(parse_eng("1MEG"), 1e6));
        assert!(close(parse_eng("1m"), 1e-3));
        assert!(close(parse_eng("1e-6"), 1e-6));
        assert!(close(parse_eng("R47"), 0.47));
    }

    #[test]
    fn part_names_are_not_numbers() {
        assert_eq!(parse_eng("LM358"), None);
        assert_eq!(parse_eng("DNP"), None);
        assert_eq!(parse_eng(""), None);
        assert_eq!(parse_eng("4.7k7"), None);
    }

    #[test]
    fn same_value_ignores_spelling() {
        assert!(same_value("100nF", "0.1uF"));
        assert!(same_value("10K", "10k"));
        assert!(!same_value("10k", "10m"));
        assert!(!same_value("1M", "1m"));
        assert!(same_value("STM32F103C8T6", " STM32F103C8T6 "));
        assert!(!same_value("LM358", "LM324"));
    }
}
