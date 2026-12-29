//! Numbers as people type them into a box. A comma is taken for a point, as most of Europe writes it, but never where
//! it could also stand between thousands: "10,000" is ten thousand to one person and ten to another.

/// Said beside a box with such a number.
pub const COMMA: &str = "Write it without a comma: it can mean two numbers";

/// Whether a comma in it can be read in two ways. "0,125" and "3,3" cannot.
pub fn two_ways(s: &str) -> bool {
    let Some((a, b)) = s.trim().split_once(',') else { return false };
    let digits = b.bytes().take_while(u8::is_ascii_digit).count();
    b.contains([',', '.']) || a.contains('.') || (digits == 3 && a.bytes().any(|b| (b'1'..=b'9').contains(&b)))
}

/// A plain number, or None.
pub fn number(s: &str) -> Option<f64> {
    if two_ways(s) {
        return None;
    }
    s.trim().replace(',', ".").parse::<f64>().ok().filter(|v| v.is_finite())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_comma_is_never_guessed() {
        for (text, want) in [("3,3", Some(3.3)), ("0,125", Some(0.125)), ("-0,125", Some(-0.125)), (" 12 ", Some(12.)), ("10,000", None), ("1,234,567", None), ("1,234.5", None), ("1.234,5", None), ("10000", Some(1e4)), ("100,00", Some(100.)), ("1.250", Some(1.25)), ("nan", None), ("", None), ("12,", Some(12.))] {
            assert_eq!(number(text), want, "{text}");
        }
    }
}
