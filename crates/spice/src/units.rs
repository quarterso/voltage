//! Numbers the way SPICE writes them: `4.7k`, `10uF`, `1Meg`, `4k7`.

/// Reads a SPICE number. Letters after the suffix are units and are ignored, as in `10uF`.
/// `M` and `m` are both milli, as in every SPICE. Mega is `Meg`.
pub fn parse_number(text: &str) -> Option<f64> {
    let t = text.trim();
    let b = t.as_bytes();
    let mut i = 0;
    if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
        i += 1;
    }
    let mut digits = 0;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
        digits += 1;
    }
    let mut has_point = false;
    if i < b.len() && b[i] == b'.' {
        has_point = true;
        i += 1;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
            digits += 1;
        }
    }
    if digits == 0 {
        return None;
    }
    let mut has_exp = false;
    if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
        let mut j = i + 1;
        if j < b.len() && (b[j] == b'+' || b[j] == b'-') {
            j += 1;
        }
        if j < b.len() && b[j].is_ascii_digit() {
            while j < b.len() && b[j].is_ascii_digit() {
                j += 1;
            }
            i = j;
            has_exp = true;
        }
    }
    let mantissa: f64 = t[..i].parse().ok()?;
    let rest = &t[i..];
    if rest.is_empty() {
        return Some(mantissa);
    }
    let (scale, used) = suffix(rest);
    let tail = &rest[used..];
    // "4k7Ω" is "4k7".
    let digits_end = |t: &str| t.len() - t.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    // The 4k7 style: the letter stands where the decimal point would be. `2R2` works the same way.
    if !has_point && !has_exp {
        let (point_len, scale) = if used > 0 {
            (0, scale)
        } else if rest.starts_with(['R', 'r']) {
            (1, 1.0)
        } else {
            (usize::MAX, 1.0)
        };
        if point_len != usize::MAX {
            let frac = &tail[point_len..];
            let (frac, unit) = frac.split_at(digits_end(frac));
            if !frac.is_empty() && (unit.is_empty() || UNITS.contains(&unit.to_lowercase().as_str())) {
                let whole = format!("{}.{}", &t[..i], frac);
                return whole.parse::<f64>().ok().map(|v| v * scale);
            }
        }
    }
    if tail.chars().all(|c| c.is_alphabetic() || c == 'Ω' || c == '°' || c == '%') {
        Some(mantissa * scale)
    } else {
        None
    }
}

/// What may stand behind a value, in small letters. The ohm has two signs that look the same.
const UNITS: [&str; 15] = ["ohm", "ohms", "\u{3c9}", "\u{2126}", "f", "farad", "h", "henry", "v", "volt", "volts", "a", "amp", "hz", "s"];

/// Whether a word on its own can belong to the number before it: "k", "kΩ", "nF", "V".
pub fn is_unit(word: &str) -> bool {
    let tail = &word[suffix(word).1..];
    tail.is_empty() && !word.is_empty() || UNITS.contains(&tail.to_lowercase().as_str())
}

/// The scale and the number of bytes of a suffix at the start of `s`. `(1.0, 0)` when there is none.
fn suffix(s: &str) -> (f64, usize) {
    let low = s.get(..3).unwrap_or("").to_ascii_lowercase();
    if low == "meg" {
        return (1e6, 3);
    }
    if low == "mil" {
        return (25.4e-6, 3);
    }
    let Some(c) = s.chars().next() else { return (1.0, 0) };
    let scale = match c {
        't' | 'T' => 1e12,
        'g' | 'G' => 1e9,
        'k' | 'K' => 1e3,
        'm' | 'M' => 1e-3,
        'u' | 'U' | 'µ' | 'μ' => 1e-6,
        'n' | 'N' => 1e-9,
        'p' | 'P' => 1e-12,
        'f' | 'F' => 1e-15,
        'a' => 1e-18,
        _ => return (1.0, 0),
    };
    (scale, c.len_utf8())
}

/// Writes a number with three significant digits and an SI prefix: `4.7k`, `1.00m`, `5.20`.
/// This is for people. `M` here is mega, as on a meter.
pub fn eng(value: f64, unit: &str) -> String {
    if value == 0.0 {
        return format!("0 {unit}").trim_end().to_string();
    }
    if !value.is_finite() {
        return format!("{value} {unit}").trim_end().to_string();
    }
    const P: [(&str, i32); 13] = [
        ("T", 12),
        ("G", 9),
        ("M", 6),
        ("k", 3),
        ("", 0),
        ("m", -3),
        ("u", -6),
        ("n", -9),
        ("p", -12),
        ("f", -15),
        ("a", -18),
        ("z", -21),
        ("y", -24),
    ];
    // Round to three digits first, so 999.9 becomes 1.00k and not 1000.
    let mag = value.abs();
    let e = mag.log10().floor() as i32;
    let rounded = (mag / 10f64.powi(e - 2)).round() * 10f64.powi(e - 2);
    let e = (rounded.log10() + 1e-9).floor() as i32;
    let group = (e.div_euclid(3) * 3).clamp(-24, 12);
    let prefix = P.iter().find(|p| p.1 == group).map_or("", |p| p.0);
    let scaled = rounded / 10f64.powi(group);
    let places = (2 - (e - group)).clamp(0, 2) as usize;
    let sign = if value < 0.0 { "-" } else { "" };
    format!("{sign}{scaled:.places$} {prefix}{unit}").trim_end().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[track_caller]
    fn near(text: &str, want: f64) {
        let got = parse_number(text).unwrap_or_else(|| panic!("{text} did not parse"));
        assert!((got - want).abs() <= want.abs() * 1e-12, "{text}: {got} is not {want}");
    }

    #[test]
    fn suffixes_and_units() {
        near("4.7k", 4700.0);
        near("10uF", 10e-6);
        near("10µF", 10e-6);
        near("10μ", 10e-6);
        near("1Meg", 1e6);
        near("1MEGohm", 1e6);
        near("1M", 1e-3);
        near("100n", 1e-7);
        near("1e3k", 1e6);
        near("-2.5E-3", -2.5e-3);
        near(".5", 0.5);
        near("5.", 5.0);
        near("10mil", 254e-6);
        near("5V", 5.0);
        near("2T", 2e12);
        near("3G", 3e9);
        near("1f", 1e-15);
        near("100Ω", 100.0);
    }

    #[test]
    fn letter_as_decimal_point() {
        near("4k7", 4700.0);
        near("2R2", 2.2);
        near("1u5", 1.5e-6);
        near("1Meg5", 1.5e6);
    }

    #[test]
    fn not_numbers() {
        for t in ["", "k", "-", ".", "1k-2", "4k7k", "1 2", "{x}", "1.2.3", "2N3904_x"] {
            assert_eq!(parse_number(t), None, "{t}");
        }
    }

    #[test]
    fn people_format() {
        assert_eq!(eng(4700.0, "ohm"), "4.70 kohm");
        assert_eq!(eng(0.001, "A"), "1.00 mA");
        assert_eq!(eng(-5.2, "V"), "-5.20 V");
        assert_eq!(eng(999.96, "V"), "1.00 kV");
        assert_eq!(eng(0.0, "V"), "0 V");
        assert_eq!(eng(25e-6, "A"), "25.0 uA");
    }
}
