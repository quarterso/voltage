//! Numbers as these files write them. Nothing here takes an exponent, "inf" or "nan".

/// A plain decimal: sign, digits, at most one point. At most 24 characters.
pub(crate) fn dec(s: &str) -> Option<f64> {
    let s = s.trim();
    if s.is_empty() || s.len() > 24 {
        return None;
    }
    let (mut digits, mut points) = (0, 0);
    for (i, c) in s.bytes().enumerate() {
        match c {
            b'0'..=b'9' => digits += 1,
            b'.' => points += 1,
            b'+' | b'-' if i == 0 => {}
            _ => return None,
        }
    }
    if digits == 0 || points > 1 {
        return None;
    }
    s.parse().ok().filter(|v: &f64| v.is_finite())
}

/// A whole number without a sign, at most nine digits.
pub(crate) fn whole(s: &str) -> Option<u32> {
    if s.is_empty() || s.len() > 9 || !s.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

/// A coordinate whose decimal point is left out. `int` and `dec` are the digits before and after the point. With
/// `pad_right` the zeros at the end were dropped, so the digits stand at the left of the full width; without it
/// the zeros at the front were dropped and the digits are simply the number in steps of 10^-dec.
pub(crate) fn implied(s: &str, int: u8, dec_digits: u8, pad_right: bool) -> Option<f64> {
    if s.contains('.') {
        return dec(s);
    }
    let (neg, digits) = match s.as_bytes().first()? {
        b'-' => (true, s.get(1..)?),
        b'+' => (false, s.get(1..)?),
        _ => (false, s),
    };
    if digits.is_empty() || digits.len() > 15 || !digits.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let mut n: f64 = digits.parse().ok()?;
    if pad_right {
        let width = usize::from(int) + usize::from(dec_digits);
        if digits.len() < width {
            n *= 10f64.powi((width - digits.len()) as i32);
        }
    }
    let v = n / 10f64.powi(i32::from(dec_digits));
    Some(if neg { -v } else { v })
}
