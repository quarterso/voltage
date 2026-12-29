//! Reads Touchstone files, `.s1p` to `.sNp`: version 1, and version 2.0 without mixed-mode data.
//!
//! The rules are those of the "Touchstone File Format Specification, Version 2.0" of the IBIS Open Forum. What is not in
//! it, or not whole, is refused with the number of its line: a cut-off file must not pass for a short sweep.

use std::ops::{Add, Div, Mul, Neg, Sub};

/// A complex number.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct C {
    pub re: f64,
    pub im: f64,
}

impl C {
    pub const ZERO: C = C { re: 0., im: 0. };
    pub const ONE: C = C { re: 1., im: 0. };

    pub fn new(re: f64, im: f64) -> C {
        C { re, im }
    }

    /// From a magnitude and an angle in degrees.
    pub fn polar(m: f64, deg: f64) -> C {
        let a = deg.to_radians();
        C::new(m * a.cos(), m * a.sin())
    }

    pub fn abs(self) -> f64 {
        self.re.hypot(self.im)
    }

    /// The angle in degrees.
    pub fn deg(self) -> f64 {
        self.im.atan2(self.re).to_degrees()
    }

    pub fn conj(self) -> C {
        C::new(self.re, -self.im)
    }

    pub fn times(self, k: f64) -> C {
        C::new(self.re * k, self.im * k)
    }

    pub fn finite(self) -> bool {
        self.re.is_finite() && self.im.is_finite()
    }
}

impl Add for C {
    type Output = C;
    fn add(self, o: C) -> C {
        C::new(self.re + o.re, self.im + o.im)
    }
}

impl Sub for C {
    type Output = C;
    fn sub(self, o: C) -> C {
        C::new(self.re - o.re, self.im - o.im)
    }
}

impl Neg for C {
    type Output = C;
    fn neg(self) -> C {
        C::new(-self.re, -self.im)
    }
}

impl Mul for C {
    type Output = C;
    fn mul(self, o: C) -> C {
        C::new(self.re * o.re - self.im * o.im, self.re * o.im + self.im * o.re)
    }
}

impl Div for C {
    type Output = C;
    fn div(self, o: C) -> C {
        let d = o.re * o.re + o.im * o.im;
        let n = self * o.conj();
        C::new(n.re / d, n.im / d)
    }
}

/// How the pairs of numbers are written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// Decibels and degrees.
    Db,
    /// Magnitude and degrees.
    Ma,
    /// Real and imaginary part.
    Ri,
}

impl Format {
    pub fn word(self) -> &'static str {
        match self { Format::Db => "DB", Format::Ma => "MA", Format::Ri => "RI" }
    }
}

/// How finely the file writes its numbers: the most decimals, and the most digits that count.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Digits {
    pub decimals: i32,
    pub counting: i32,
}

impl Digits {
    pub(super) const NONE: Digits = Digits { decimals: i32::MIN, counting: 0 };

    pub(super) fn take(&mut self, token: &str) {
        let (m, e) = token.split_once(['e', 'E']).map_or((token, 0), |(m, e)| (m, e.parse::<i32>().unwrap_or(0).clamp(-400, 400)));
        let decimals = m.split_once('.').map_or(0, |x| x.1.len().min(400) as i32) - e;
        let bare: String = m.chars().filter(char::is_ascii_digit).collect();
        self.decimals = self.decimals.max(decimals);
        self.counting = self.counting.max(bare.trim_start_matches('0').len().min(400) as i32);
    }

    /// Half a step of the last digit of a number of this size. Programs leave zeros away at the end, so it is the finest
    /// number of the file that says how fine they are, and not each number for itself.
    pub fn half_step(self, v: f64) -> f64 {
        if self.counting == 0 {
            return 0.;
        }
        let fixed = 10f64.powi(-self.decimals);
        let counted = if v == 0. { 0. } else { 10f64.powi(v.abs().log10().floor() as i32 - self.counting + 1) };
        fixed.max(counted) / 2.
    }
}

/// One line of the noise data of a 2-port file.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Noise {
    pub freq: f64,
    /// The lowest noise figure, in dB.
    pub figure: f64,
    /// The source reflection that gives it.
    pub source: C,
    /// The noise resistance in ohms.
    pub resistance: f64,
}

/// A network as S-parameters over frequency.
#[derive(Debug, Clone, PartialEq)]
pub struct Network {
    pub ports: usize,
    /// In hertz, rising.
    pub freq: Vec<f64>,
    /// Row by row for each frequency.
    s: Vec<C>,
    /// The reference resistance of each port, in ohms.
    pub reference: Vec<f64>,
    pub version: &'static str,
    /// The letter of the option line: S, Y, Z, G or H.
    pub kind: char,
    pub format: Format,
    pub noise: Vec<Noise>,
    pub notes: Vec<String>,
    /// Of the first and the second number of each pair. None when the values were converted to S.
    pub digits: Option<(Digits, Digits)>,
    /// Parameters that are exactly 0 at every frequency, as an analyser writes those it did not measure.
    pub empty: Vec<(usize, usize)>,
    /// The last number of the file may be cut off: which one, and why. Nothing made of this file is a plain pass then.
    pub perhaps_cut: Option<(String, String)>,
}

/// More than any analyser has, and a file name cannot ask for more memory than this.
const MOST_PORTS: usize = 256;
/// No S-parameter is this large. A number like that is a unit or a column gone wrong.
const MOST: f64 = 1e6;

impl Network {
    /// S of row `i` and column `j`, both counted from 1, at the `k`th frequency.
    pub fn at(&self, k: usize, i: usize, j: usize) -> C {
        self.s[k * self.ports * self.ports + (i - 1) * self.ports + j - 1]
    }

    pub fn is_empty_at(&self, i: usize, j: usize) -> bool {
        self.empty.contains(&(i, j))
    }

    /// How far the magnitude of a value, and the value itself in the plane, can be off by the digits of the file alone.
    pub fn doubt(&self, v: C) -> (f64, f64) {
        let Some((a, b)) = self.digits else { return (0., 0.) };
        let m = v.abs();
        match self.format {
            Format::Ri => {
                let d = a.half_step(v.re).hypot(b.half_step(v.im));
                (d, d)
            }
            Format::Ma | Format::Db => {
                let dm = if self.format == Format::Ma { a.half_step(m) } else if m > 0. { m * (10f64.powf(a.half_step(20. * m.log10()) / 20.) - 1.) } else { 0. };
                (dm, dm.hypot(m * b.half_step(v.deg()).to_radians()))
            }
        }
    }
}

/// The ports that the name of a file gives: 2 for "amp.s2p".
pub fn ports_of(name: &str) -> Option<usize> {
    let e = name.rsplit_once('.')?.1.to_ascii_lowercase();
    e.strip_prefix('s')?.strip_suffix('p')?.parse().ok()
}

/// Whether a file is one of these by its name.
pub fn is_one(name: &str) -> bool {
    ports_of(name).is_some() || name.to_ascii_lowercase().ends_with(".ts")
}

struct Options {
    unit: f64,
    kind: char,
    format: Format,
    r: f64,
}

fn options(rest: &str) -> Result<Options, String> {
    let mut o = Options { unit: 1e9, kind: 'S', format: Format::Ma, r: 50. };
    let resistance = |t: &str| t.parse::<f64>().ok().filter(|r| r.is_finite() && *r > 0.).ok_or_else(|| format!("the reference resistance \"{t}\" is not a number above 0. A complex reference is not in the format"));
    let mut words = rest.split_whitespace();
    while let Some(w) = words.next() {
        match w.to_ascii_lowercase().as_str() {
            "hz" => o.unit = 1.,
            "khz" => o.unit = 1e3,
            "mhz" => o.unit = 1e6,
            "ghz" => o.unit = 1e9,
            "s" | "y" | "z" | "g" | "h" => o.kind = w.chars().next().unwrap_or('S').to_ascii_uppercase(),
            "db" => o.format = Format::Db,
            "ma" => o.format = Format::Ma,
            "ri" => o.format = Format::Ri,
            "r" => o.r = resistance(words.next().unwrap_or_default())?,
            // "R50", as some programs write it.
            x if x.starts_with('r') && x[1..].starts_with(|c: char| c.is_ascii_digit()) => o.r = resistance(&x[1..])?,
            _ => return Err(format!("\"{w}\" does not belong into the option line. It is written as: # GHz S MA R 50")),
        }
    }
    Ok(o)
}

/// Solves `m · x = b` for a square `m` and as many columns as `b` has. None when it has no one answer.
fn solve(mut m: Vec<C>, mut b: Vec<C>, n: usize) -> Option<Vec<C>> {
    let size = m.iter().map(|v| v.abs()).fold(0., f64::max);
    for c in 0..n {
        let p = (c..n).max_by(|x, y| m[x * n + c].abs().total_cmp(&m[y * n + c].abs()))?;
        if !(m[p * n + c].abs() > 1e-13 * size) {
            return None;
        }
        for k in 0..n {
            m.swap(c * n + k, p * n + k);
            b.swap(c * n + k, p * n + k);
        }
        for r in (0..n).filter(|r| *r != c) {
            let f = m[r * n + c] / m[c * n + c];
            for k in 0..n {
                m[r * n + k] = m[r * n + k] - f * m[c * n + k];
                b[r * n + k] = b[r * n + k] - f * b[c * n + k];
            }
        }
    }
    Some((0..n * n).map(|i| b[i] / m[(i / n) * n + i / n]).collect())
}

/// Y, Z, G or H as S. The matrix is normalized to the reference: with v = a + b and i = a - b each kind becomes `m · b = n · a`.
fn to_s(kind: char, x: &[C], n: usize) -> Option<Vec<C>> {
    let id = |i: usize| if i / n == i % n { C::ONE } else { C::ZERO };
    let (m, b): (Vec<C>, Vec<C>) = match kind {
        'Z' => (0..n * n).map(|i| (x[i] + id(i), x[i] - id(i))).unzip(),
        'Y' => (0..n * n).map(|i| (id(i) + x[i], id(i) - x[i])).unzip(),
        'H' => (vec![C::ONE + x[0], -x[1], x[2], -(C::ONE + x[3])], vec![x[0] - C::ONE, x[1], x[2], x[3] - C::ONE]),
        'G' => (vec![C::ONE + x[0], -x[1], -x[2], C::ONE + x[3]], vec![C::ONE - x[0], -x[1], x[2], x[3] - C::ONE]),
        _ => return Some(x.to_vec()),
    };
    solve(m, b, n).filter(|s| s.iter().all(|v| v.finite()))
}

/// Version 2 writes Y, Z, G and H in ohms and siemens. This brings them to the reference of each port.
fn normalize(kind: char, x: &mut [C], n: usize, r: &[f64]) {
    for (i, v) in x.iter_mut().enumerate() {
        let (a, b) = (r[i / n], r[i % n]);
        *v = v.times(match (kind, i) {
            ('Z', _) => 1. / (a * b).sqrt(),
            ('Y', _) => (a * b).sqrt(),
            ('H', 0) => 1. / r[0],
            ('H', 3) => r[1],
            ('G', 0) => r[0],
            ('G', 3) => 1. / r[1],
            ('H', _) => (r[1] / r[0]).sqrt(),
            ('G', _) => (r[0] / r[1]).sqrt(),
            _ => 1.,
        });
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Shape {
    Full,
    Lower,
    Upper,
}

#[derive(PartialEq)]
enum Place {
    Head,
    Information,
    Network,
    Noise,
    End,
}

/// Reads a file. `name` gives the number of ports for version 1.
pub fn read(name: &str, bytes: &[u8]) -> Result<Network, String> {
    if bytes.contains(&0) {
        return Err("it is not a text file".into());
    }
    let text = String::from_utf8_lossy(bytes).replace("\r\n", "\n").replace('\r', "\n");
    let text = text.trim_start_matches('\u{feff}');
    let named = ports_of(name);
    let (mut version, mut opt, mut ports) = ("", None::<Options>, None::<usize>);
    let (mut order, mut shape, mut count, mut noise_count) = (None::<bool>, Shape::Full, None::<usize>, None::<usize>);
    let (mut reference, mut wants_reference) = (vec![], false);
    let (mut place, mut data_seen) = (Place::Head, false);
    let (mut freq, mut raw, mut noise): (Vec<f64>, Vec<C>, Vec<Noise>) = (vec![], vec![], vec![]);
    // The values of the frequency that is being read, and the line it began on.
    let (mut block, mut began): (Vec<f64>, usize) = (vec![], 0);
    let mut lines_of: Vec<usize> = vec![];
    let mut digits = (Digits::NONE, Digits::NONE);
    let mut notes: Vec<String> = vec![];
    let mut last = (0, String::new());
    // How the numbers of the last column are written, and the second numbers of the pairs of one frequency.
    let (mut column, mut seconds): (Vec<(usize, usize, usize)>, Vec<(usize, usize, usize)>) = (vec![], vec![]);
    for (i, line) in text.split('\n').enumerate() {
        let at = i + 1;
        let t = line.split('!').next().unwrap_or_default().trim();
        if t.is_empty() {
            continue;
        }
        let bad = |why: String| format!("line {at}: {why}");
        if place == Place::End {
            return Err(bad("there is text after [End]".into()));
        }
        // Free text up to its end, whatever it begins with.
        if place == Place::Information && !t.to_lowercase().split_whitespace().collect::<Vec<_>>().join(" ").starts_with("[end information]") {
            continue;
        }
        if let Some(rest) = t.strip_prefix('#') {
            if opt.is_some() {
                notes.push(format!("Line {at} is a second option line. It was ignored, as the format says."));
                continue;
            }
            opt = Some(options(rest).map_err(bad)?);
            continue;
        }
        if t.starts_with('[') {
            let Some((word, arg)) = t[1..].split_once(']') else { return Err(bad("a keyword has no closing bracket".into())) };
            let (word, arg) = (word.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase(), arg.trim());
            if version.is_empty() {
                if word != "version" {
                    return Err(bad(format!("[{word}] is a keyword of version 2, and the file has no [Version] line before it")));
                }
                if opt.is_some() || data_seen {
                    return Err(bad("[Version] has to be the first line".into()));
                }
                if arg != "2.0" {
                    return Err(bad(format!("version \"{arg}\" is not read here. Versions 1 and 2.0 are")));
                }
                version = "2.0";
                continue;
            }
            let Some(o) = &opt else { return Err(bad(format!("[{word}] stands before the option line, such as # GHz S MA R 50"))) };
            if wants_reference && ports != Some(reference.len()) {
                return Err(bad(format!("[Reference] has {} values for {} ports", reference.len(), ports.unwrap_or(0))));
            }
            wants_reference = false;
            let number = || arg.parse::<usize>().ok().filter(|n| *n > 0).ok_or_else(|| format!("line {at}: \"{arg}\" is not a whole number above 0"));
            if ports.is_none() && word != "number of ports" {
                return Err(bad("[Number of Ports] has to be the first keyword after the option line".into()));
            }
            if matches!(place, Place::Network | Place::Noise) && !matches!(word.as_str(), "noise data" | "end") {
                return Err(bad(format!("[{word}] stands after the data has begun")));
            }
            match word.as_str() {
                "number of ports" if ports.is_none() => {
                    let n = number()?;
                    if named.is_some_and(|m| m != n) {
                        return Err(bad(format!("the file says {n} ports and its name says {}", named.unwrap_or(0))));
                    }
                    if matches!(o.kind, 'G' | 'H') && n != 2 {
                        return Err(bad(format!("{}-parameters are for 2 ports only", o.kind)));
                    }
                    ports = Some(n);
                }
                "two-port data order" | "two-port order" if order.is_none() => match arg {
                    "21_12" => order = Some(true),
                    "12_21" => order = Some(false),
                    _ => return Err(bad(format!("the order \"{arg}\" is neither 21_12 nor 12_21"))),
                },
                "number of frequencies" if count.is_none() => count = Some(number()?),
                "number of noise frequencies" if noise_count.is_none() => noise_count = Some(number()?),
                "reference" if reference.is_empty() => {
                    wants_reference = true;
                    for w in arg.split_whitespace() {
                        reference.push(w.parse::<f64>().ok().filter(|r| r.is_finite() && *r > 0.).ok_or_else(|| bad(format!("the reference \"{w}\" is not a number above 0")))?);
                    }
                }
                "matrix format" => shape = match arg.to_lowercase().as_str() {
                    "full" => Shape::Full,
                    "lower" => Shape::Lower,
                    "upper" => Shape::Upper,
                    _ => return Err(bad(format!("the matrix format \"{arg}\" is none of Full, Lower and Upper"))),
                },
                "mixed-mode order" => return Err(bad("mixed-mode data is not read here. Save the file with single-ended ports".into())),
                "begin information" => place = Place::Information,
                "end information" if place == Place::Information => place = Place::Head,
                "network data" => {
                    if count.is_none() {
                        return Err(bad("[Number of Frequencies] is missing before the data".into()));
                    }
                    if ports == Some(2) && order.is_none() && shape == Shape::Full {
                        return Err(bad("[Two-Port Data Order] is missing, so nobody can tell S21 from S12".into()));
                    }
                    place = Place::Network;
                }
                "noise data" if place == Place::Network && ports == Some(2) && noise_count.is_some() => {
                    if !block.is_empty() {
                        return Err(format!("line {began}: the values of this frequency end before they are complete. The file is cut off or damaged"));
                    }
                    place = Place::Noise;
                }
                "end" => place = Place::End,
                _ => return Err(bad(format!("[{word}] is not known, stands twice, or stands in the wrong place"))),
            }
            last = (at, String::new());
            continue;
        }
        let words: Vec<&str> = t.split_whitespace().collect();
        let mut values = Vec::with_capacity(words.len());
        for w in &words {
            values.push(w.parse::<f64>().ok().filter(|v| v.is_finite()).ok_or_else(|| bad(format!("\"{}\" is not a number", w.chars().take(40).collect::<String>())))?);
        }
        if wants_reference && ports != Some(reference.len()) {
            if reference.len() + values.len() > ports.unwrap_or(0) || values.iter().any(|v| *v <= 0.) {
                return Err(bad("[Reference] needs one number above 0 for each port".into()));
            }
            reference.extend(values);
            continue;
        }
        let Some(o) = &opt else { return Err(bad("the data begins before the option line, such as # GHz S MA R 50".into())) };
        if version.is_empty() {
            if place == Place::Head {
                ports = Some(named.ok_or_else(|| bad("the number of ports is not known. A version 1 file gives it in its name, such as amp.s2p".into()))?);
                place = Place::Network;
            }
        } else if place == Place::Head {
            return Err(bad("there are numbers before [Network Data]".into()));
        }
        data_seen = true;
        let n = ports.unwrap_or(0);
        if n == 0 || n > MOST_PORTS {
            return Err(bad(format!("{n} ports are not read here. From 1 to {MOST_PORTS} are")));
        }
        if matches!(o.kind, 'G' | 'H') && n != 2 {
            return Err(bad(format!("{}-parameters are for 2 ports only", o.kind)));
        }
        let pairs = if shape == Shape::Full { n * n } else { n * (n + 1) / 2 };
        let whole = 1 + 2 * pairs;
        // Version 1 has no mark before the noise data. Five numbers and a frequency that is not above the last one are it.
        if version.is_empty() && n == 2 && place == Place::Network && block.is_empty() && values.len() == 5 {
            match freq.last() {
                Some(f) if values[0] * o.unit <= *f => place = Place::Noise,
                _ => return Err(bad("5 of 9 numbers are here. The file is cut off or damaged. If this is noise data, its first frequency must not be above the last one of the S-parameters".into())),
            }
        }
        if place == Place::Noise {
            if values.len() != 5 {
                return Err(bad(format!("noise data has 5 numbers in a line, and here are {}. The file is cut off or damaged", values.len())));
            }
            let f = values[0] * o.unit;
            if noise.last().is_some_and(|l: &Noise| f <= l.freq) || f < 0. {
                return Err(bad("the frequencies of the noise data have to rise".into()));
            }
            if noise.is_empty() && freq.last().is_some_and(|l| f > *l) {
                return Err(bad("the first frequency of the noise data is above the last one of the S-parameters".into()));
            }
            if values[2] < 0. || values[4] < 0. {
                return Err(bad("the noise data has a magnitude or a resistance below 0".into()));
            }
            if noise.is_empty() {
                (column, seconds) = (vec![], vec![]);
            }
            last = (at, words[4].to_string());
            column.push(written(words[4]));
            noise.push(Noise { freq: f, figure: values[1], source: C::polar(values[2], values[3]), resistance: values[4] * if version.is_empty() { o.r } else { 1. } });
            continue;
        }
        if block.is_empty() {
            began = at;
            seconds.clear();
        }
        if version.is_empty() {
            // A frequency makes the count of its line odd, and the lines that go on with it have pairs only.
            if n <= 2 && values.len() != whole {
                return Err(bad(format!("{} of {whole} numbers are here. The file is cut off or damaged, or it is not a {n}-port file", values.len())));
            }
            if (values.len() % 2 == 1) != block.is_empty() {
                return Err(bad(if block.is_empty() { "a frequency and pairs of numbers are expected here".into() } else { format!("a new frequency begins before the one of line {began} is complete: {} of {whole} numbers", block.len()) }));
            }
        }
        if block.len() + values.len() > whole {
            return Err(bad(format!("there are more than the {whole} numbers of one frequency of a {n}-port file")));
        }
        for (k, w) in words.iter().enumerate() {
            match block.len() + k {
                0 => {}
                p if p % 2 == 1 => digits.0.take(w),
                _ => {
                    digits.1.take(w);
                    seconds.push(written(w));
                }
            }
        }
        last = (at, words.last().map(|w| w.to_string()).unwrap_or_default());
        block.extend(values);
        if block.len() < whole {
            continue;
        }
        let f = block[0] * o.unit;
        if f < 0. || !f.is_finite() {
            return Err(format!("line {began}: the frequency is below 0 or too large"));
        }
        if freq.last().is_some_and(|l| f <= *l) {
            return Err(format!("line {began}: the frequency does not rise"));
        }
        let mut values = Vec::with_capacity(pairs);
        for p in block[1..].chunks_exact(2) {
            let v = match o.format {
                Format::Ri => C::new(p[0], p[1]),
                Format::Ma if p[0] < 0. => return Err(format!("line {began}: a magnitude is below 0")),
                Format::Ma => C::polar(p[0], p[1]),
                Format::Db => C::polar(10f64.powf(p[0] / 20.), p[1]),
            };
            if !v.finite() || (o.kind == 'S' && v.abs() > MOST) {
                return Err(format!("line {began}: a value is too large for an S-parameter. Is it {} data?", o.format.word()));
            }
            values.push(v);
        }
        let from = raw.len();
        raw.resize(from + n * n, C::ZERO);
        let mut next = values.into_iter();
        for r in 0..n {
            for c in 0..n {
                let (r, c) = match shape {
                    // The order of 2 ports: S11, S21, S12, S22, unless version 2 says the other one.
                    Shape::Full if n == 2 && order != Some(false) => (c, r),
                    Shape::Full => (r, c),
                    Shape::Lower if c <= r => (r, c),
                    Shape::Upper if c >= r => (r, c),
                    _ => continue,
                };
                let v = next.next().unwrap_or_default();
                raw[from + r * n + c] = v;
                if shape != Shape::Full {
                    raw[from + c * n + r] = v;
                }
            }
        }
        freq.push(f);
        column.push(written(&last.1));
        lines_of.push(began);
        block.clear();
    }
    let Some(o) = opt else { return Err("it has no option line, such as # GHz S MA R 50, so it is no Touchstone file".into()) };
    let n = ports.unwrap_or(0);
    if !block.is_empty() {
        return Err(format!("line {began}: {} of {} numbers are here. The file is cut off", block.len(), 1 + 2 * if shape == Shape::Full { n * n } else { n * (n + 1) / 2 }));
    }
    if freq.is_empty() {
        return Err("it has no data".into());
    }
    if let Some(c) = count.filter(|c| *c != freq.len()) {
        return Err(format!("line {}: the data ends with {} frequencies, and [Number of Frequencies] says {c}. The file is cut off or damaged", last.0, freq.len()));
    }
    if let Some(c) = noise_count.filter(|c| *c != noise.len()) {
        return Err(format!("line {}: there are {} lines of noise data, and [Number of Noise Frequencies] says {c}. The file is cut off or damaged", last.0, noise.len()));
    }
    // No line end after the last number: it may be cut inside, and 60.00 reads as 6. Its column tells.
    let mut perhaps_cut = None;
    let open_end = !text.ends_with(char::is_whitespace) && !text.rsplit('\n').next().unwrap_or_default().contains('!');
    if open_end && place != Place::End {
        column.pop();
        if column.is_empty() {
            seconds.pop();
            column = seconds;
        }
        match cut_inside(&last.1, &column) {
            Cut::Yes => return Err(format!("line {}: the last number, {}, is shorter than the others of its column and no line end follows. The file is cut off", last.0, last.1)),
            Cut::Maybe => perhaps_cut = Some((format!("line {}, the last number, {}", last.0, last.1), "no line end follows it and others of its column are longer, so the file may be cut off inside it. Export the file again, or add a line end if it is whole".into())),
            Cut::No => {}
        }
    }
    let own = !reference.is_empty();
    if own && reference.len() != n {
        return Err(format!("[Reference] has {} values for {n} ports", reference.len()));
    }
    let reference = if own { reference } else { vec![o.r; n] };
    if o.kind != 'S' {
        let (v2, unit) = (!version.is_empty(), n * n);
        for (k, at) in lines_of.iter().enumerate() {
            let x = &mut raw[k * unit..(k + 1) * unit];
            if v2 {
                normalize(o.kind, x, n, &reference);
            }
            let s = to_s(o.kind, x, n).ok_or_else(|| format!("line {at}: these {}-parameters have no S-parameters", o.kind))?;
            x.copy_from_slice(&s);
        }
        notes.push(format!("The file has {}-parameters. They were converted to S{}.", o.kind, if v2 { "" } else { ", read as normalized to the reference, as version 1 of the format says. Some programs write them in ohms or siemens: check one value" }));
    }
    let empty = (1..=n).flat_map(|i| (1..=n).map(move |j| (i, j))).filter(|(i, j)| raw.iter().skip((i - 1) * n + j - 1).step_by(n * n).all(|v| *v == C::ZERO)).collect();
    let digits = (o.kind == 'S').then_some(digits);
    Ok(Network { ports: n, freq, s: raw, reference, version: if version.is_empty() { "1" } else { version }, kind: o.kind, format: o.format, noise, notes, digits, empty, perhaps_cut })
}

/// How a number is written: its decimals, the digits of its exponent, and all its digits.
pub(super) fn written(w: &str) -> (usize, usize, usize) {
    let (m, e) = w.split_once(['e', 'E']).unwrap_or((w, ""));
    let count = |t: &str| t.chars().filter(char::is_ascii_digit).count();
    (m.split_once('.').map_or(0, |x| count(x.1)), count(e), count(w))
}

#[derive(Debug, PartialEq)]
pub(super) enum Cut {
    No,
    /// Shorter than the longest of its column, in a column where the numbers have different lengths.
    Maybe,
    Yes,
}

/// Whether a last number with no line end after it was cut, seen from the others of its column.
pub(super) fn cut_inside(last: &str, column: &[(usize, usize, usize)]) -> Cut {
    let l = written(last);
    let Some(first) = column.first() else { return Cut::No };
    let same = column.iter().all(|c| (c.0, c.1) == (first.0, first.1));
    if same && (first.0, first.1) != (0, 0) {
        return if l.0 < first.0 || l.1 < first.1 { Cut::Yes } else { Cut::No };
    }
    if column.iter().any(|c| l.2 < c.2) { Cut::Maybe } else { Cut::No }
}
