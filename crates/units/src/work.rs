//! Sums with names in them: "wide / 2 - 3 mm". A number without a unit stands in the one of its box, so a person may
//! write "wide + 5" where a length belongs.

use crate::{Kind, units};

/// The value of a name, in basic units.
pub type Names<'a> = dyn Fn(&str) -> Option<(f64, Kind)> + 'a;

#[derive(Clone, Copy)]
struct V {
    v: f64,
    k: Kind,
    /// A number on which no unit stood yet.
    bare: bool,
}

struct Reader<'a> {
    s: &'a str,
    at: usize,
    names: &'a Names<'a>,
    /// What a bare number is worth where a length or another kind is wanted.
    plain: (f64, Kind),
    /// The unit of the answer: what `round` rounds to, for a value of its kind that is not a length.
    answer: (f64, Kind),
    deep: usize,
}

/// Works out what stands in a box. `plain` is the unit of a number that has none.
pub fn work(text: &str, kind: Kind, plain: &str, names: &Names) -> Result<f64, String> {
    let p = units(plain).ok_or_else(|| format!("\"{plain}\" is not a unit that is known here."))?;
    run(text, kind, p, p, names)
}

/// Works out a formula whose answer is wanted in `unit`. A number without a unit stays a plain number.
pub fn work_to(text: &str, unit: &str, names: &Names) -> Result<f64, String> {
    let answer = units(unit).ok_or_else(|| format!("\"{unit}\" is not a unit that is known here."))?;
    run(text, answer.1, (1., Kind::NUMBER), answer, names)
}

fn run(text: &str, kind: Kind, p: (f64, Kind), answer: (f64, Kind), names: &Names) -> Result<f64, String> {
    if text.trim().is_empty() {
        return Err("A number is needed here.".into());
    }
    let mut r = Reader { s: text, at: 0, names, plain: p, answer, deep: 0 };
    let v = r.sum()?;
    r.skip();
    if r.at < text.len() {
        return Err(format!("\"{}\" was not understood.", &text[r.at..]));
    }
    let v = if v.bare { V { v: v.v * p.0, k: p.1, bare: false } } else { v };
    if v.k != kind {
        return Err(format!("This has to be {}, and \"{}\" is {}.", kind.word(), text.trim(), v.k.word()));
    }
    r.held(v).map(|v| v.v)
}

/// The names that stand in a text.
pub fn names_in(text: &str) -> Vec<String> {
    let (mut out, mut last) = (vec![], ' ');
    let mut at = 0;
    while let Some(c) = text[at..].chars().next() {
        if c.is_alphabetic() || c == '_' {
            let n = text[at..].find(|c: char| !(c.is_alphanumeric() || c == '_')).map_or(text.len(), |n| at + n);
            // Letters right after a number are its unit.
            if !last.is_ascii_digit() {
                out.push(text[at..n].to_string());
            }
            at = n;
            last = 'a';
        } else {
            at += c.len_utf8();
            if !c.is_whitespace() {
                last = c;
            }
        }
    }
    out
}

impl Reader<'_> {
    fn skip(&mut self) {
        while let Some(c) = self.s[self.at..].chars().next().filter(|c| c.is_whitespace()) {
            self.at += c.len_utf8();
        }
    }

    fn eat(&mut self, any: &[char]) -> Option<char> {
        self.skip();
        let c = self.s[self.at..].chars().next().filter(|c| any.contains(c))?;
        self.at += c.len_utf8();
        Some(c)
    }

    /// Every step has to be a number: `min(x / 0, 5 mm)` would else be 5 mm, and the step with no answer would be hidden.
    fn held(&self, v: V) -> Result<V, String> {
        if v.v.is_finite() { Ok(v) } else { Err(format!("\"{}\" has no answer.", self.s.trim())) }
    }

    fn sum(&mut self) -> Result<V, String> {
        self.deep += 1;
        if self.deep > 40 {
            return Err("There are too many brackets in it.".into());
        }
        let mut a = self.product()?;
        while let Some(op) = self.eat(&['+', '-', '−']) {
            let mut b = self.product()?;
            if a.k != b.k {
                // "wide + 5": the 5 stands in the unit of the box.
                let (ka, kb) = (a.k, b.k);
                for (x, y) in [(&mut a, kb), (&mut b, ka)] {
                    if x.bare && self.plain.1 == y {
                        *x = V { v: x.v * self.plain.0, k: y, bare: false };
                    }
                }
            }
            if a.k != b.k {
                return Err(format!("{} and {} cannot be added.", crate::first(a.k.word()), b.k.word()));
            }
            a = self.held(V { v: if op == '+' { a.v + b.v } else { a.v - b.v }, k: a.k, bare: a.bare && b.bare })?;
        }
        self.deep -= 1;
        Ok(a)
    }

    fn product(&mut self) -> Result<V, String> {
        let mut a = self.one(true)?;
        while let Some(op) = self.eat(&['*', '/', '·', '×']) {
            let b = self.one(false)?;
            let by = op == '/';
            a = self.held(V { v: if by { a.v / b.v } else { a.v * b.v }, k: a.k.times(b.k, if by { -1 } else { 1 }), bare: a.bare && b.bare })?;
        }
        Ok(a)
    }

    /// One number, name or bracket, held as [`Self::held`] says. `first` says that no "*" or "/" stands before it.
    fn one(&mut self, first: bool) -> Result<V, String> {
        let v = self.value(first)?;
        self.held(v)
    }

    fn value(&mut self, first: bool) -> Result<V, String> {
        if self.eat(&['-', '−']).is_some() {
            let a = self.one(first)?;
            return Ok(V { v: -a.v, ..a });
        }
        self.eat(&['+']);
        if self.eat(&['(']).is_some() {
            let a = self.sum()?;
            return if self.eat(&[')']).is_some() { Ok(a) } else { Err("A bracket is not closed.".into()) };
        }
        self.skip();
        let rest = &self.s[self.at..];
        let Some(c) = rest.chars().next() else { return Err("Something is missing at the end.".into()) };
        if c.is_ascii_digit() || c == '.' {
            let mut end = rest.find(|c: char| !(c.is_ascii_digit() || c == '.')).unwrap_or(rest.len());
            if let Some(e) = rest[end..].strip_prefix(['e', 'E']) && e.trim_start_matches(['-', '+']).starts_with(|c: char| c.is_ascii_digit()) {
                let sign = e.len() - e.trim_start_matches(['-', '+']).len();
                end += 1 + sign + e[sign..].find(|c: char| !c.is_ascii_digit()).unwrap_or(e.len() - sign);
            }
            let mut v: f64 = rest[..end].parse().map_err(|_| format!("\"{}\" is not a number.", &rest[..end]))?;
            self.at += end;
            if let Some((all, at)) = self.fraction(&rest[..end], first) {
                (v, self.at) = (all, at);
            }
            // Its unit, after a space or not.
            let from = self.at;
            self.skip();
            let rest = &self.s[self.at..];
            let n = self.unit_length(rest);
            if n == 0 {
                self.at = from;
                return Ok(V { v, k: Kind::NUMBER, bare: true });
            }
            let (f, k) = units(&rest[..n]).ok_or_else(|| format!("\"{}\" is not a unit that is known here.", &rest[..n]))?;
            self.at += n;
            return Ok(V { v: v * f, k, bare: false });
        }
        if c.is_alphabetic() || c == '_' {
            let n = rest.find(|c: char| !(c.is_alphanumeric() || c == '_')).unwrap_or(rest.len());
            let name = &rest[..n];
            self.at += n;
            if self.eat(&['(']).is_some() {
                let a = self.sum()?;
                let b = if self.eat(&[',', ';']).is_some() { Some(self.sum()?) } else { None };
                if self.eat(&[')']).is_none() {
                    return Err("A bracket is not closed.".into());
                }
                let plain = |v: f64| V { v, k: Kind::NUMBER, bare: false };
                return Ok(match (name, b) {
                    ("sin", None) => plain(a.v.to_radians().sin()),
                    ("cos", None) => plain(a.v.to_radians().cos()),
                    ("tan", None) => plain(a.v.to_radians().tan()),
                    ("abs", None) => V { v: a.v.abs(), ..a },
                    // A length goes to whole millimetres. Another kind is rounded in the unit of the answer: in kg, m² or s
                    // a small value would become 0 and pass a limit.
                    ("round", None) => {
                        // In a formula for a percent a plain number may be a share or a count: 0.126 may be 13 %, 3.4 may be 3.
                        // To guess wrong turns a FAIL into a PASS, so it is not rounded.
                        if a.k == Kind::NUMBER && self.answer.1 == Kind::NUMBER && self.answer.0 != 1. {
                            return Err("round(…) in a formula for a percent has no answer: it may mean a whole percent or a whole number. Round a count in a formula of its own.".into());
                        }
                        let by = if a.k == Kind::LENGTH {
                            1e-3
                        } else if a.k == self.answer.1 {
                            self.answer.0
                        } else if a.k == Kind::NUMBER {
                            1.
                        } else {
                            return Err(format!("round(…) has no unit to round {} in here: it rounds a length, a plain number, or a value of the kind of the answer.", a.k.word()));
                        };
                        V { v: (a.v / by).round() * by, ..a }
                    }
                    ("sqrt", None) if a.k.0.iter().all(|x| x % 2 == 0) => V { v: a.v.sqrt(), k: Kind(a.k.0.map(|x| x / 2)), bare: a.bare },
                    ("min", Some(b)) if a.k == b.k => V { v: a.v.min(b.v), bare: a.bare && b.bare, ..a },
                    ("max", Some(b)) if a.k == b.k => V { v: a.v.max(b.v), bare: a.bare && b.bare, ..a },
                    _ => return Err(format!("{name}(…) is not known here, or not with these values.")),
                });
            }
            if name == "pi" && (self.names)(name).is_none() {
                return Ok(V { v: std::f64::consts::PI, k: Kind::NUMBER, bare: false });
            }
            return (self.names)(name).map(|(v, k)| V { v, k, bare: false }).ok_or_else(|| format!("There is no value called {name}."));
        }
        Err(format!("\"{rest}\" was not understood."))
    }

    /// How far the unit at the start of a text reaches. "g/cm3" goes on, "10 mm/2" and "10 mm/wide" do not.
    fn unit_length(&self, rest: &str) -> usize {
        let word = |s: &str| s.find(|c: char| !(c.is_alphabetic() || c == '°' || c == '%' || c == '"')).unwrap_or(s.len());
        let power = |s: &str| s.find(|c: char| !matches!(c, '0'..='9' | '²' | '³' | '⁴' | '^')).unwrap_or(s.len());
        let mut n = word(rest);
        if n == 0 {
            return 0;
        }
        n += power(&rest[n..]);
        while let Some(more) = rest[n..].strip_prefix(['/', '·']) {
            let m = word(more);
            let m = m + power(&more[m..]);
            let sign = rest[n..].len() - more.len();
            if m == 0 || (self.names)(&more[..m]).is_some() || units(&more[..m]).is_none() {
                break;
            }
            n += sign + m;
        }
        n
    }

    /// "1/4 in" and "1 1/2 in" are one number with that unit, as a drawing has them. Given the first whole number, this is
    /// what all of it is worth and where its unit begins. Only before a unit with a size, so "360/4" stays a division,
    /// and "1/4" is one number only where no "*" or "/" stands before it.
    fn fraction(&self, whole: &str, first: bool) -> Option<(f64, usize)> {
        let digits = |s: &str| s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
        if !whole.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let rest = &self.s[self.at..];
        let next = rest.trim_start();
        let n = digits(next);
        // "1 1/2": the top of the fraction comes after a space.
        let mixed = next.len() < rest.len() && n > 0 && next[n..].trim_start().starts_with('/');
        let (top, rest) = if mixed { (&next[..n], &next[n..]) } else { (whole, rest) };
        let under = rest.trim_start().strip_prefix('/')?.trim_start();
        let (under, unit) = under.split_at(digits(under));
        let (top, under): (f64, f64) = (top.parse().ok()?, under.parse().ok()?);
        let word = unit.trim_start();
        if units(&word[..self.unit_length(word)]).is_none_or(|u| u.1 == Kind::NUMBER) {
            return None;
        }
        // As in a box for one number: "1 3/2" can be read in two ways.
        let all = if mixed { (0. < top && top < under).then(|| whole.parse::<f64>().ok().map(|w| w + top / under))?? } else { (first && under != 0.).then(|| top / under)? };
        Some((all, self.s.len() - unit.len()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sums_with_names() {
        let names = |n: &str| match n { "wide" => Some((0.04, Kind::LENGTH)), "n" => Some((4., Kind::NUMBER)), _ => None };
        let mm = |t: &str| work(t, Kind::LENGTH, "mm", &names).map(|v| (v * 1e9).round() / 1e6);
        for (t, want) in [("12", 12.), ("12 mm", 12.), ("wide / 2 - 3 mm", 17.), ("wide + 5", 45.), ("5 + wide", 45.), ("(wide - 2*5mm)/n", 7.5), ("1.2 cm", 12.), ("-wide/2", -20.), ("wide*cos(60)", 20.), ("max(wide, 5 cm)", 50.), ("10 mm/wide*1 mm", 0.25), ("2*3", 6.), ("1 in + 0", 25.4), ("sqrt(wide*wide)", 40.)] {
            assert_eq!(mm(t), Ok(want), "{t}");
        }
        assert_eq!(work("2.7 g/cm3 * 2", Kind::DENSITY, "g/cm3", &names), Ok(5400.));
        assert_eq!(work("360/n", Kind::NUMBER, "", &names), Ok(90.));
        assert_eq!(mm("wide * wide").unwrap_err(), "This has to be a length, and \"wide * wide\" is an area.");
        assert_eq!(mm("high").unwrap_err(), "There is no value called high.");
        assert_eq!(mm("5 N + wide").unwrap_err(), "A force and a length cannot be added.");
        for bad in ["", "5 +", "(5", "5)", "wide wide", "1/0", "5 xy", "* 3"] {
            assert!(mm(bad).is_err(), "{bad}");
        }
        assert_eq!(names_in("wide / 2 - 3 mm + sin(turn_1)"), ["wide", "sin", "turn_1"]);
    }

    /// A drawing has "1/4 in" and "1 1/2 in" as one size. By hand, with 1 in = 25.4 mm: 6.35 mm and 38.1 mm.
    #[test]
    fn a_fraction_with_a_unit_is_one_size() {
        let names = |n: &str| (n == "wide").then_some((0.04, Kind::LENGTH));
        let mm = |t: &str| work(t, Kind::LENGTH, "mm", &names).map(|v| (v * 1e9).round() / 1e6);
        for (t, want) in [("1/4 in", 6.35), ("1/4in", 6.35), ("1/4\"", 6.35), ("3/8 in", 9.525), ("1 1/2 in", 38.1), ("-1/4 in", -6.35), ("-1 1/2 in", -38.1), ("wide - 1/4 in", 33.65), ("wide + 1 1/2 in", 78.1), ("(1/4 in)*2", 12.7), ("1/4 in * 2", 12.7), ("2*(1/4 in)", 12.7)] {
            assert_eq!(mm(t), Ok(want), "{t}");
        }
        // A division stays a division: after another one, and where the unit has no size.
        assert_eq!(mm("wide/2"), Ok(20.));
        assert_eq!(mm("10 mm/2"), Ok(5.));
        // 40 mm x 40 mm / 2 / (4 in) = 800 / 101.6 mm = 7.874016 mm.
        assert_eq!(mm("wide*wide/2/4 in"), Ok(7.874016));
        assert_eq!(work("360/4", Kind::NUMBER, "", &names), Ok(90.));
        assert_eq!(work("360/4 deg", Kind::NUMBER, "", &names), Ok(90.));
        // What can be read in two ways is still refused.
        for bad in ["3 3/2 in", "1 1/2", "1 000/2 mm", "1/0 in"] {
            assert!(mm(bad).is_err(), "{bad}: {:?}", mm(bad));
        }
    }
}
