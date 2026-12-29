//! The bracketed lists that KiCad's files are made of, each with its place in the text. The text stays the document:
//! whoever changes something puts new words at such a place, and everything else stays as it was.

use std::borrow::Cow;
use std::ops::Range;

/// One piece of a file: a word, a text in quotes, or a list `(name item item ...)`.
#[derive(Debug, Clone)]
pub struct Node<'a> {
    kind: Kind<'a>,
    from: u32,
    to: u32,
}

#[derive(Debug, Clone)]
enum Kind<'a> {
    Word(&'a str),
    Text(Cow<'a, str>),
    List(Vec<Node<'a>>),
}

/// KiCad counts in steps of 100 nm. Whole numbers, so that two ends meet or do not.
pub type At = (i64, i64);

/// Steps in a millimetre.
pub const MM: f64 = 1e4;

impl<'a> Node<'a> {
    pub fn name(&self) -> &str {
        self.items().first().map_or("", Node::text)
    }

    pub fn text(&self) -> &str {
        match &self.kind {
            Kind::Word(w) => w,
            Kind::Text(t) => t,
            Kind::List(_) => "",
        }
    }

    /// It stands there without quotes, such as `hide` in old files.
    pub fn is_word(&self, word: &str) -> bool {
        matches!(self.kind, Kind::Word(w) if w == word)
    }

    pub fn is_text(&self) -> bool {
        matches!(self.kind, Kind::Text(_))
    }

    pub fn items(&self) -> &[Node<'a>] {
        if let Kind::List(v) = &self.kind { v } else { &[] }
    }

    pub fn at(&self, i: usize) -> &str {
        self.items().get(i).map_or("", Node::text)
    }

    pub fn all<'b>(&'b self, name: &'b str) -> impl Iterator<Item = &'b Node<'a>> {
        self.items().iter().filter(move |n| n.name() == name)
    }

    pub fn one<'b>(&'b self, name: &str) -> Option<&'b Node<'a>> {
        self.items().iter().find(|n| n.name() == name)
    }

    /// Where it stands in the file, its brackets or quotes with it.
    pub fn place(&self) -> Range<usize> {
        self.from as usize..self.to as usize
    }

    pub fn num(&self, i: usize) -> f32 {
        self.at(i).parse().ok().filter(|v: &f32| v.is_finite()).unwrap_or(0.)
    }

    /// Two numbers of a list in this one: `(start 1 2)`.
    pub fn pair(&self, name: &str) -> Option<(f32, f32)> {
        self.one(name).map(|n| (n.num(1), n.num(2)))
    }

    pub fn step(&self, i: usize) -> i64 {
        self.at(i).parse::<f64>().ok().filter(|v| v.abs() < 1e6).map_or(0, |v| (v * MM).round() as i64)
    }

    pub fn spot(&self) -> At {
        self.one("at").map_or((0, 0), |a| (a.step(1), a.step(2)))
    }

    /// "(dnp yes)", and in older files "(dnp)".
    pub fn yes(&self, name: &str) -> bool {
        self.one(name).is_some_and(|n| matches!(n.at(1), "yes" | ""))
    }

    pub fn says(&self, name: &str, word: &str) -> bool {
        self.one(name).is_some_and(|n| n.at(1) == word) || self.items().iter().skip(1).any(|n| n.is_word(word))
    }

    pub fn hidden(&self) -> bool {
        let here = |n: &Node| n.says("hide", "yes") || n.items().iter().skip(1).any(|n| n.is_word("hide"));
        here(self) || self.one("effects").is_some_and(here)
    }

    /// What a property of this name says.
    pub fn field(&self, names: &[&str]) -> String {
        self.property(names).map(|p| p.at(2).to_string()).unwrap_or_default()
    }

    pub fn property(&self, names: &[&str]) -> Option<&Node<'a>> {
        self.all("property").find(|p| names.contains(&p.at(1)))
    }

    pub fn uuid(&self) -> &str {
        self.one("uuid").map_or("", |u| u.at(1))
    }
}

/// Deeper than any real file. It keeps a made-up one from using all the memory for its levels.
const DEEPEST: usize = 200;

pub fn parse(text: &str) -> Result<Node<'_>, String> {
    let b = text.as_bytes();
    if u32::try_from(b.len()).is_err() {
        return Err("it is larger than 4 GB".into());
    }
    let (mut open, mut i): (Vec<(usize, Vec<Node>)>, usize) = (vec![], 0);
    while i < b.len() {
        match b[i] {
            b'(' => {
                if open.len() >= DEEPEST {
                    return Err("its brackets go deeper than a KiCad file's".into());
                }
                open.push((i, vec![]));
                i += 1;
            }
            b')' => {
                let (from, v) = open.pop().ok_or("it has a closing bracket too many")?;
                i += 1;
                let done = Node { kind: Kind::List(v), from: from as u32, to: i as u32 };
                match open.last_mut() {
                    Some(up) => up.1.push(done),
                    None => return Ok(done),
                }
            }
            b'"' => {
                let (mut s, begin) = (Cow::Borrowed(""), i);
                let mut from = i + 1;
                let mut j = from;
                loop {
                    match b.get(j) {
                        None => return Err("a text in it has no end".into()),
                        Some(b'"') => break,
                        Some(b'\\') => {
                            s.to_mut().push_str(&text[from..j]);
                            let c = text[j + 1..].chars().next().ok_or("a text in it has no end")?;
                            s.to_mut().push(if c == 'n' { '\n' } else { c });
                            j += 1 + c.len_utf8();
                            from = j;
                        }
                        Some(_) => j += 1,
                    }
                }
                if s.is_empty() { s = Cow::Borrowed(&text[from..j]) } else { s.to_mut().push_str(&text[from..j]) }
                i = j + 1;
                if let Some(l) = open.last_mut() {
                    l.1.push(Node { kind: Kind::Text(s), from: begin as u32, to: i as u32 });
                }
            }
            c if c.is_ascii_whitespace() => i += 1,
            _ => {
                let from = i;
                while i < b.len() && !b[i].is_ascii_whitespace() && !matches!(b[i], b'(' | b')' | b'"') {
                    i += 1;
                }
                match open.last_mut() {
                    Some(l) => l.1.push(Node { kind: Kind::Word(&text[from..i]), from: from as u32, to: i as u32 }),
                    None => return Err("it does not begin with a bracket".into()),
                }
            }
        }
    }
    Err("it ends before its brackets close".into())
}

/// A text as it stands in a file, with its quotes.
pub fn quoted(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '"' | '\\' => o.extend(['\\', c]),
            '\n' => o += "\\n",
            // Nothing else below a space has a place in a name.
            c if c.is_control() => o.push(' '),
            c => o.push(c),
        }
    }
    o + "\""
}

/// Millimetres as KiCad writes them: "3.81", "-1.27", "0".
pub fn mm(v: i64) -> String {
    let (whole, rest) = (v.unsigned_abs() / 10_000, v.unsigned_abs() % 10_000);
    let s = if rest == 0 { whole.to_string() } else { format!("{whole}.{rest:04}").trim_end_matches('0').to_string() };
    if v < 0 { format!("-{s}") } else { s }
}

/// One list written over several lines with tabs, as KiCad does since version 8. `text` is a list in one line.
pub fn tidy(text: &str, depth: usize) -> String {
    let Ok(n) = parse(text) else { return text.into() };
    let mut o = String::new();
    lines(text, &n, depth, &mut o);
    o
}

fn lines(text: &str, n: &Node, depth: usize, o: &mut String) {
    let tabs = |o: &mut String, d: usize| (0..d).for_each(|_| o.push('\t'));
    tabs(o, depth);
    let lists = n.items().iter().any(|i| !i.items().is_empty());
    if !lists {
        return *o += &text[n.place()];
    }
    o.push('(');
    let mut first = true;
    for i in n.items().iter().take_while(|i| i.items().is_empty()) {
        if !std::mem::take(&mut first) {
            o.push(' ');
        }
        *o += &text[i.place()];
    }
    let rest = n.items().iter().skip_while(|i| i.items().is_empty());
    if n.name() == "pts" {
        o.push('\n');
        tabs(o, depth + 1);
        *o += &rest.map(|i| &text[i.place()]).collect::<Vec<_>>().join(" ");
    } else {
        for i in rest {
            o.push('\n');
            if i.items().is_empty() {
                tabs(o, depth + 1);
                *o += &text[i.place()];
            } else {
                lines(text, i, depth + 1, o);
            }
        }
    }
    o.push('\n');
    tabs(o, depth);
    o.push(')');
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_piece_knows_its_place() {
        let t = r#"(a "x \"y\" \\ z" (b 1.5 "ü") hide)"#;
        let n = parse(t).unwrap();
        assert_eq!(n.at(1), "x \"y\" \\ z");
        assert_eq!(&t[n.items()[1].place()], r#""x \"y\" \\ z""#);
        assert_eq!(&t[n.one("b").unwrap().place()], r#"(b 1.5 "ü")"#);
        assert_eq!(&t[n.place()], t);
        assert_eq!(quoted("x \"y\" \\ z"), r#""x \"y\" \\ z""#);
        assert_eq!(n.one("b").unwrap().at(2), "ü");
    }

    #[test]
    fn numbers_are_written_as_kicad_does() {
        for (v, s) in [(38_100, "3.81"), (-12_700, "-1.27"), (0, "0"), (1_000_000, "100"), (-1, "-0.0001"), (50, "0.005")] {
            assert_eq!(mm(v), s);
            assert_eq!(parse(&format!("(at {s} 0)")).unwrap().step(1), v);
        }
    }

    #[test]
    fn a_list_is_laid_out_in_lines() {
        assert_eq!(tidy(r#"(wire (pts (xy 1 2) (xy 3 4)) (uuid "a"))"#, 1), "\t(wire\n\t\t(pts\n\t\t\t(xy 1 2) (xy 3 4)\n\t\t)\n\t\t(uuid \"a\")\n\t)");
    }
}
