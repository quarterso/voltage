//! Channels that are worked out from others, one on each line of `voltage-math.txt` beside the captures:
//!
//! ```text
//! P = CH1 * CH2
//! Vd = CH1 - CH2
//! I [A] = CH3 / 0.1
//! ```
//!
//! Such a channel is measured, held against limits and drawn as one of the file. The unit follows from the channels
//! (V times A is W) or stands in brackets. A channel that is cut at the end of its range, or has no step, passes that on.
//! The doubt grows with what goes in: the steps of each channel and the accuracy of the scope, carried through the sum.
//! For a channel in W or A the energy or the charge over the capture is noted.

use std::path::Path;

use super::{edges, named, File, Row};
use crate::measure;

/// The file beside the captures.
pub const MATH: &str = "voltage-math.txt";

#[derive(Debug, Clone, PartialEq)]
enum Node {
    Num(f64),
    Channel(String),
    Abs(Box<Node>),
    Neg(Box<Node>),
    Two(char, Box<Node>, Box<Node>),
}

/// One line.
#[derive(Debug, Clone, PartialEq)]
pub struct Math {
    pub name: String,
    pub unit: Option<&'static str>,
    /// The line as it was written.
    pub text: String,
    expr: Node,
}

struct Reader<'a> {
    left: &'a str,
}

impl Reader<'_> {
    fn space(&mut self) {
        self.left = self.left.trim_start();
    }

    fn eat(&mut self, c: char) -> bool {
        self.space();
        match self.left.strip_prefix(c) {
            Some(rest) => {
                self.left = rest;
                true
            }
            None => false,
        }
    }

    fn take(&mut self, n: usize) -> String {
        let (a, b) = self.left.split_at(n);
        self.left = b;
        a.to_string()
    }

    fn sum(&mut self, depth: usize) -> Result<Node, String> {
        let mut a = self.product(depth)?;
        loop {
            let op = if self.eat('+') { '+' } else if self.eat('-') { '-' } else { return Ok(a) };
            a = Node::Two(op, Box::new(a), Box::new(self.product(depth)?));
        }
    }

    fn product(&mut self, depth: usize) -> Result<Node, String> {
        let mut a = self.one(depth)?;
        loop {
            let op = if self.eat('*') { '*' } else if self.eat('/') { '/' } else { return Ok(a) };
            a = Node::Two(op, Box::new(a), Box::new(self.one(depth)?));
        }
    }

    fn one(&mut self, depth: usize) -> Result<Node, String> {
        if depth > 32 {
            return Err("too many brackets".into());
        }
        if self.eat('-') {
            return Ok(Node::Neg(Box::new(self.one(depth + 1)?)));
        }
        if self.eat('(') {
            let inside = self.sum(depth + 1)?;
            return if self.eat(')') { Ok(inside) } else { Err("a bracket is not closed".into()) };
        }
        if self.eat('"') {
            let end = self.left.find('"').ok_or("a quotation mark is not closed")?;
            let name = self.take(end);
            self.eat('"');
            return Ok(Node::Channel(name));
        }
        let first = self.left.chars().next().ok_or("something is missing at the end")?;
        if first.is_ascii_digit() || first == '.' {
            let b = self.left.as_bytes();
            let mut n = 0;
            while n < b.len() && (b[n].is_ascii_digit() || b[n] == b'.' || matches!(b[n], b'e' | b'E') || matches!(b[n], b'+' | b'-') && n > 0 && matches!(b[n - 1], b'e' | b'E')) {
                n += 1;
            }
            let word = self.take(n);
            return word.parse::<f64>().ok().filter(|v| v.is_finite()).map(Node::Num).ok_or_else(|| format!("{word} is no number"));
        }
        if first.is_alphabetic() || first == '_' {
            let n = self.left.find(|c: char| !(c.is_alphanumeric() || c == '_' || c == '.')).unwrap_or(self.left.len());
            let name = self.take(n);
            if name.eq_ignore_ascii_case("abs") && self.eat('(') {
                let inside = self.sum(depth + 1)?;
                return if self.eat(')') { Ok(Node::Abs(Box::new(inside))) } else { Err("a bracket is not closed".into()) };
            }
            return Ok(Node::Channel(name));
        }
        Err(format!("\"{first}\" is not understood here. A channel with such a name goes in quotation marks"))
    }
}

fn line(t: &str) -> Result<Math, String> {
    let (left, right) = t.split_once('=').ok_or("write it as: P = CH1 * CH2")?;
    let left = left.trim();
    let (name, unit) = match left.strip_suffix(']').and_then(|l| l.rsplit_once('[')) {
        Some((name, u)) => {
            let unit = match u.trim() {
                "V" => "V",
                "A" => "A",
                "W" => "W",
                "Ω" | "ohm" => "Ω",
                other => return Err(format!("the unit is V, A, W or ohm, not {other}. A factor goes into the sum, such as / 1000")),
            };
            (name.trim(), Some(unit))
        }
        None => (left, None),
    };
    if name.is_empty() || name.contains(['[', ']', '"', '*']) {
        return Err("the name in front of = is missing or has a sign that a name cannot have".into());
    }
    let mut r = Reader { left: right };
    let expr = r.sum(0)?;
    r.space();
    if !r.left.is_empty() {
        return Err(format!("\"{}\" is left over", r.left));
    }
    Ok(Math { name: name.to_string(), unit, text: t.to_string(), expr })
}

/// Reads the file. One line that cannot be read refuses all, and names its number.
pub fn parse(text: &str) -> Result<Vec<Math>, String> {
    let (mut out, mut bad): (Vec<Math>, Vec<String>) = (vec![], vec![]);
    for (n, raw) in text.trim_start_matches('\u{feff}').lines().enumerate() {
        let t = raw.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        match line(t) {
            Ok(m) if out.iter().any(|o| o.name.eq_ignore_ascii_case(&m.name)) => bad.push(format!("{MATH} line {}, \"{t}\": {} is made twice", n + 1, m.name)),
            Ok(m) => out.push(m),
            Err(e) => bad.push(format!("{MATH} line {}, \"{t}\": {e}", n + 1)),
        }
    }
    if bad.is_empty() { Ok(out) } else { Err(bad.join("\n")) }
}

/// The file beside the captures, empty when there is none.
pub fn read(folder: &Path) -> Result<String, String> {
    match quarter_report::read_text(folder.join(MATH), 1 << 20) {
        Ok(t) => Ok(t),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(format!("{MATH} was not read: {e}")),
    }
}

/// Adds a line to the file beside the captures. A line that cannot be read is not written.
pub fn add(folder: &Path, new: &str) -> Result<(), String> {
    if new.trim().is_empty() || new.contains('\n') {
        return Err("write one line, such as P = CH1 * CH2".into());
    }
    let mut text = read(folder)?;
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    text.push_str(new.trim());
    text.push('\n');
    parse(&text)?;
    let at = folder.join(MATH);
    let half = at.with_extension("quarter.half");
    std::fs::write(&half, text).and_then(|()| std::fs::rename(&half, &at)).map_err(|e| format!("{} was not written: {e}", at.display()))
}

/// What a part of a sum comes to. One value when it is a number alone.
struct Got {
    y: Vec<f64>,
    /// How far off each value may be.
    off: f64,
    /// None for a number without a unit, "" when the unit is not known.
    unit: Option<String>,
    cut: bool,
    flat: bool,
    unsure: &'static str,
}

fn at(y: &[f64], i: usize) -> f64 {
    if y.len() == 1 { y[0] } else { y.get(i).copied().unwrap_or(f64::NAN) }
}

fn most(y: &[f64]) -> f64 {
    y.iter().filter(|v| v.is_finite()).fold(0., |m, v| m.max(v.abs()))
}

fn unit_of(op: char, a: Option<&str>, b: Option<&str>) -> Option<String> {
    let out = match (op, a, b) {
        ('+' | '-' | '*', None, None) | ('/', None, None) => return None,
        ('+' | '-' | '*', Some(u), None) | ('+' | '-' | '*', None, Some(u)) | ('/', Some(u), None) => u,
        ('+' | '-', Some(a), Some(b)) if a == b => a,
        ('*', Some("V"), Some("A")) | ('*', Some("A"), Some("V")) => "W",
        ('/', Some(a), Some(b)) if a == b && !a.is_empty() => return None,
        ('/', Some("V"), Some("A")) => "Ω",
        ('/', Some("W"), Some("V")) | ('/', Some("V"), Some("Ω")) => "A",
        ('/', Some("W"), Some("A")) => "V",
        _ => "",
    };
    Some(out.to_string())
}

struct Among<'a> {
    file: usize,
    rows: &'a [Row],
    f: &'a File,
    accuracy: f64,
    offset: Option<(f64, &'static str)>,
}

fn work(n: &Node, a: &Among) -> Result<Got, String> {
    Ok(match n {
        Node::Num(v) => Got { y: vec![*v], off: 0., unit: None, cut: false, flat: false, unsure: "" },
        Node::Channel(name) => {
            let found = named(a.rows, a.f, a.file, name);
            let &[k] = found.as_slice() else {
                return Err(if found.is_empty() { format!("This file has no channel {name}.") } else { format!("More than one channel of this file is called {name}.") });
            };
            let r = &a.rows[k];
            if let Some(Err(why)) = &r.probe {
                return Err(why.clone());
            }
            let offset = a.offset.filter(|o| o.1 == r.unit).map_or(0., |o| o.0);
            Got { off: r.step + (a.accuracy * most(&r.samples) + offset) / 2., y: r.samples.clone(), unit: Some(r.unit.clone()), cut: r.ends.0 || r.ends.1, flat: r.flat.0 || r.flat.1, unsure: r.unsure }
        }
        Node::Abs(x) => {
            let x = work(x, a)?;
            Got { y: x.y.iter().map(|v| v.abs()).collect(), ..x }
        }
        Node::Neg(x) => {
            let x = work(x, a)?;
            Got { y: x.y.iter().map(|v| -v).collect(), ..x }
        }
        Node::Two(op, p, q) => {
            let (p, q) = (work(p, a)?, work(q, a)?);
            let n = p.y.len().max(q.y.len());
            let y: Vec<f64> = (0..n).map(|i| {
                let (u, v) = (at(&p.y, i), at(&q.y, i));
                match op {
                    '+' => u + v,
                    '-' => u - v,
                    '*' => u * v,
                    _ => if v == 0. { f64::NAN } else { u / v },
                }
            }).collect();
            let off = match op {
                '+' | '-' => p.off + q.off,
                '*' => most(&p.y) * q.off + most(&q.y) * p.off,
                _ => {
                    let least = q.y.iter().filter(|v| v.is_finite() && **v != 0.).fold(f64::INFINITY, |m, v| m.min(v.abs()));
                    if least.is_finite() { p.off / least + most(&p.y) * q.off / (least * least) } else { 0. }
                }
            };
            Got { y, off, unit: unit_of(*op, p.unit.as_deref(), q.unit.as_deref()), cut: p.cut || q.cut, flat: p.flat || q.flat, unsure: if p.unsure.is_empty() { q.unsure } else { p.unsure } }
        }
    })
}

/// The row of one channel of math in one file, from the rows of that file.
pub(super) fn row(m: &Math, file: usize, rows: &[Row], f: &File, accuracy: f64, offset: Option<(f64, &'static str)>) -> Result<Row, String> {
    if rows.iter().any(|r| r.file == file && r.channel.eq_ignore_ascii_case(&m.name)) {
        return Err(format!("This file has a channel {} already.", m.name));
    }
    again(m, file, rows, f, accuracy, offset)
}

/// The same, also when the row is there already.
pub(super) fn again(m: &Math, file: usize, rows: &[Row], f: &File, accuracy: f64, offset: Option<(f64, &'static str)>) -> Result<Row, String> {
    let got = work(&m.expr, &Among { file, rows, f, accuracy, offset })?;
    if got.y.len() != f.time.len() {
        return Err("It names no channel.".into());
    }
    let unit = m.unit.map(String::from).or(got.unit).unwrap_or_default();
    let samples = got.y;
    let measured = measure::capture(&f.time, &samples);
    let lost = samples.iter().filter(|v| !v.is_finite()).count();
    let why = match &measured {
        Some(_) => String::new(),
        None if lost > 0 => format!("{lost} samples have no number: a channel of it has none there, or it is a division by 0."),
        None => "There are too few samples.".into(),
    };
    let (rises, cycles) = edges(&f.time, &samples, measured.as_ref(), got.off, got.unsure);
    Ok(Row { file, channel: m.name.clone(), unit, given: false, measured, rises, cycles, ends: (got.cut, got.cut), flat: (got.flat, got.flat), step: got.off, unsure: got.unsure, why, samples, band: None, range: 0., probe: None })
}

/// The energy of a power or the charge of a current over the capture, in words.
pub(super) fn total(r: &Row, f: &File) -> Option<String> {
    let (what, unit) = match r.unit.as_str() {
        "W" => ("Energy", "J"),
        "A" => ("Charge", "C"),
        _ => return None,
    };
    if !f.timed || f.assumed || r.ends != (false, false) || r.samples.iter().any(|v| !v.is_finite()) {
        return None;
    }
    let sum: f64 = f.time.windows(2).zip(r.samples.windows(2)).map(|(t, v)| (t[1] - t[0]) * (v[0] + v[1]) / 2.).sum();
    Some(format!("{what} of {} over the whole capture: {}", r.channel, quarter_report::text(sum, unit)))
}
