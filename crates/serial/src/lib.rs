//! Lines that a board prints, turned into curves. Nobody has to change their firmware for it: `temp=23.5 hum=40`,
//! `temp: 23.5, hum: 40`, `23.5,40`, `>temp:23.5` and a line of JSON all give numbers with names.

use std::collections::VecDeque;

/// One line as it came.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    /// Seconds since the port was opened.
    pub t: f64,
    pub text: String,
    /// We sent it, and the board did not.
    pub ours: bool,
    /// Kernel drew it, between what the board said: "new firmware, 14:03, commit abc1234".
    pub mark: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Channel {
    pub name: String,
    pub t: VecDeque<f64>,
    pub v: VecDeque<f64>,
    /// The line each point came in, counted from 1. 0 for a point with the board's own time, which says the moment.
    line: VecDeque<u64>,
}

/// What came over a port, and the numbers in it. Old lines go when there are too many, so it can run for days.
#[derive(Debug, Clone, Default)]
pub struct Record {
    pub lines: VecDeque<Line>,
    pub channels: Vec<Channel>,
    /// The beginning of a line that has not ended yet, and when its last byte came.
    rest: Vec<u8>,
    rest_t: f64,
    /// Names for rows of bare numbers, from a head such as "time,temp,hum".
    heads: Vec<String>,
    /// Lines that went away, so that their numbers still count up.
    pub gone: u64,
    pub bytes: u64,
    /// The line being read is a piece: the one before it was cut, or it began before anybody listened.
    broken: bool,
    /// Lines that had numbers in them and gave no point, because the line was cut, damaged, or begun before we listened.
    pub skipped: u64,
    /// How often a curve began anew because the board's clock went back. Only its last run is kept.
    pub restarts: u32,
}

const LINES: usize = 20_000;
const POINTS: usize = 500_000;
const CHANNELS: usize = 64;
/// A line without an end is cut here: it is no text, or the speed is wrong.
const LONG: usize = 4096;

impl Record {
    /// The port was just opened: the first line may have begun before we listened, so its numbers are no points.
    pub fn listening_began(&mut self) {
        self.rest.clear();
        self.broken = true;
    }

    /// Takes bytes as they come from the port, in pieces of any size.
    pub fn take(&mut self, t: f64, b: &[u8]) {
        self.bytes += b.len() as u64;
        for x in b {
            if *x == b'\n' || self.rest.len() >= LONG {
                let l = std::mem::take(&mut self.rest);
                // A line cut for being too long is a piece, and so is the one that goes on after it.
                let cut = *x != b'\n';
                let piece = std::mem::replace(&mut self.broken, cut) || cut;
                self.line(t, &l, piece);
            }
            if *x != b'\n' {
                self.rest.push(*x);
                self.rest_t = t;
            }
        }
    }

    /// Something that we sent.
    pub fn sent(&mut self, t: f64, text: &str) {
        self.keep(Line { t, text: text.into(), ours: true, mark: false });
    }

    /// A line of our own between the board's, such as the one that says new firmware is on it. It has no numbers.
    pub fn mark(&mut self, t: f64, text: &str) {
        self.keep(Line { t, text: text.into(), ours: false, mark: true });
    }

    /// The log as text, a line for each line, as it would be copied: the time, then what was said. What we sent starts
    /// with "> ", a line of our own with "-- ".
    pub fn text(&self) -> String {
        let mut all: String = self.lines.iter().map(|l| format!("{:.3}  {}{}\n", l.t, if l.ours { "> " } else if l.mark { "-- " } else { "" }, l.text)).collect();
        let open = self.open();
        if !open.is_empty() {
            all += &format!("{:.3}  {open}\n", self.rest_t);
        }
        all
    }

    /// What stands there without an end: a prompt, or a question.
    pub fn open(&self) -> String {
        clean(&self.rest)
    }

    /// When the last byte of it came.
    pub fn open_t(&self) -> f64 {
        self.rest_t
    }

    /// The port is closed, so what stands without an end gets none: it is kept as a line. No number of it is drawn.
    pub fn ended(&mut self) {
        if !self.open().is_empty() {
            let l = std::mem::take(&mut self.rest);
            self.line(self.rest_t, &l, true);
        }
    }

    fn keep(&mut self, l: Line) {
        self.lines.push_back(l);
        if self.lines.len() > LINES {
            self.lines.pop_front();
            self.gone += 1;
        }
    }

    fn line(&mut self, t: f64, b: &[u8], piece: bool) {
        let text = clean(b);
        // A byte that is no text, or a control byte, may have taken the place of a digit: no number of that line is believed.
        let damaged = std::str::from_utf8(b).is_err() || b.iter().any(|c| (*c < 0x20 && !matches!(c, b'\t' | b'\r' | 0x1b)) || *c == 0x7f);
        // The hexadecimal lines of a Zephyr core dump are no numbers to draw.
        let mut found = if text.starts_with("#CD:") { vec![] } else { numbers(&text) };
        if (piece || damaged) && !found.is_empty() {
            self.skipped += 1;
            found.clear();
        }
        let head_ok = !(piece || damaged);
        let bare = found.iter().all(|f| f.0.is_empty());
        if found.is_empty() && head_ok {
            let words: Vec<&str> = text.split([',', ';', '\t']).map(str::trim).collect();
            // A head is names only: a boot log's "clk_drv:0x00,q_drv:0x00" is none.
            if words.len() > 1 && words.iter().all(|w| !w.is_empty() && w.len() < 40 && w.starts_with(|c: char| c.is_alphabetic() || c == '_') && !w.contains([':', '='])) {
                self.heads = words.into_iter().map(String::from).collect();
            }
        }
        let headed = bare && found.len() == self.heads.len();
        // The lines of one read share their time: the number of the line keeps them apart in the table.
        let row = self.gone + self.lines.len() as u64 + 1;
        for (i, (name, at, v)) in found.into_iter().enumerate() {
            let name = if !name.is_empty() { name } else if headed { self.heads[i].clone() } else { format!("value {}", i + 1) };
            self.put(name, at.unwrap_or(t), v, if at.is_some() { 0 } else { row });
        }
        self.keep(Line { t, text, ours: false, mark: false });
    }

    fn put(&mut self, name: String, t: f64, v: f64, line: u64) {
        let c = match self.channels.iter_mut().position(|c| c.name == name) {
            Some(i) => &mut self.channels[i],
            None if self.channels.len() < CHANNELS => {
                self.channels.push(Channel { name, t: VecDeque::new(), v: VecDeque::new(), line: VecDeque::new() });
                self.channels.last_mut().expect("just put there")
            }
            None => return,
        };
        // Its clock began anew when the board did.
        if c.t.back().is_some_and(|l| t < *l) {
            (c.t, c.v, c.line) = Default::default();
            self.restarts += 1;
        }
        c.t.push_back(t);
        c.v.push_back(v);
        c.line.push_back(line);
        if c.t.len() > POINTS {
            c.t.pop_front();
            c.v.pop_front();
            c.line.pop_front();
        }
    }

    /// How often a channel comes in a second.
    pub fn rate(&self, c: &Channel) -> Option<f64> {
        let n = c.t.len().min(200);
        let (a, z) = (*c.t.get(c.t.len() - n)?, *c.t.back()?);
        (n > 2 && z > a).then(|| (n - 1) as f64 / (z - a))
    }

    /// Everything as a table, for any other program: a row for each line with numbers, and one for each moment of the
    /// board's own clock.
    pub fn csv(&self) -> String {
        let q = |s: &str| if s.contains([',', '"', '\n']) { format!("\"{}\"", s.replace('"', "\"\"")) } else { s.to_string() };
        let mut o = format!("time_s,{}\n", self.channels.iter().map(|c| q(&c.name)).collect::<Vec<_>>().join(","));
        let mut at = vec![0usize; self.channels.len()];
        let key = |c: &Channel, i: usize| c.t.get(i).copied().zip(c.line.get(i).copied());
        loop {
            let Some(next) = self.channels.iter().zip(&at).filter_map(|(c, i)| key(c, *i)).min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1))) else { return o };
            o += &format!("{:.6}", next.0);
            for (c, i) in self.channels.iter().zip(&mut at) {
                o.push(',');
                if key(c, *i) == Some(next) {
                    o += &c.v[*i].to_string();
                    *i += 1;
                }
            }
            o.push('\n');
        }
    }
}

/// Text for a person: without the colours that a terminal would draw, and with a mark for what is no text.
fn clean(b: &[u8]) -> String {
    let s = String::from_utf8_lossy(b);
    let (mut o, mut it) = (String::with_capacity(s.len()), s.chars().peekable());
    while let Some(c) = it.next() {
        if c == '\x1b' {
            if it.peek() == Some(&'[') {
                it.next();
                while it.next().is_some_and(|c| !c.is_ascii_alphabetic()) {}
            }
        } else if c == '\t' || !c.is_control() {
            o.push(c);
        }
    }
    o
}

type Found = (String, Option<f64>, f64);

/// The name before a sign: "Motor temp", "Sensor 1" and "Inside (C)" are names, and of a sentence only its last word.
/// A tag such as "[sensor]" goes.
fn name_of(s: &str, clock: bool) -> &str {
    let s = s.trim();
    let s = if s.starts_with('[') { s.split_once(']').map_or(s, |x| x.1.trim()) } else { s };
    let words: Vec<&str> = s.split_whitespace().map(|w| w.trim_matches(|c: char| c == '"' || c == '\'')).collect();
    let unit = |w: &str| (w.starts_with('(') && w.ends_with(')')) || (w.starts_with('[') && w.ends_with(']'));
    // A short number counts a sensor. It stands last, or before the unit: elsewhere it is a value without a sign.
    let count = |i: usize| (1..=2).contains(&words[i].len()) && words[i].bytes().all(|b| b.is_ascii_digit()) && words.get(i + 1).map_or(!clock, |n| unit(n));
    let short = words.len() <= 3 && words.iter().enumerate().all(|(i, w)| w.starts_with(|c: char| c.is_alphabetic() || c == '_') || (i > 0 && (unit(w) || count(i))));
    let name = if short { s } else { s.rsplit([' ', '[']).next().unwrap_or(s) }.trim_matches(|c: char| c == '"' || c == '\'');
    // The bracket that closes a unit stays with it.
    if name.contains('[') { name } else { name.trim_matches(']') }
}

/// The numbers of a line, with their names when they have one, and with the time when the board says it.
pub fn numbers(line: &str) -> Vec<Found> {
    let l = line.trim();
    // Teleplot: ">name:value", ">name:ms:value", with a unit behind "§" and flags behind "|".
    if let Some(r) = l.strip_prefix('>') {
        let r = r.split(['§', '|']).next().unwrap_or("");
        let Some((name, v)) = r.split_once(':') else { return vec![] };
        // Many values with one name: the last one is now.
        let one = v.split(';').next_back().unwrap_or(v);
        return match one.split_once(':') {
            Some((ms, v)) => ms.trim().parse::<f64>().ok().filter(|t| t.is_finite()).zip(number(v)).map(|(t, v)| (name.trim().to_string(), Some(t / 1000.), v)),
            None => number(one).map(|v| (name.trim().to_string(), None, v)),
        }.into_iter().collect();
    }
    // A log line has a head before its numbers: "I (1234) main: temp=23". Its number is a clock and no value.
    let l = after_arduino_head(l).unwrap_or(l);
    let l = match l.split_once(") ") {
        Some((h, r)) if h.len() < 16 && h.starts_with(['I', 'W', 'E', 'D', 'V']) && h[1..].trim_start().starts_with('(') => r.split_once(": ").map_or(r, |x| x.1),
        _ => l,
    };
    let l = l.trim_start_matches('{').trim_end_matches('}');
    let mut out: Vec<Found> = vec![];
    let parts: Vec<&str> = if l.contains([',', ';', '\t']) { l.split([',', ';', '\t']).map(str::trim).filter(|p| !p.is_empty()).collect() } else { vec![l] };
    let mut bare = 0;
    for p in &parts {
        match p.find(['=', ':']).filter(|i| *i > 0) {
            Some(_) => {
                // Several in one piece: "temp=23.5 hum=40".
                let mut rest = *p;
                while let Some(i) = rest.find(['=', ':']).filter(|i| *i > 0) {
                    // "Time 12:30" is a clock: the 12 counts no sensor. Only those words say so: "Sensor 1:23" is a reading.
                    let digits = rest[i + 1..].bytes().take_while(u8::is_ascii_digit).count();
                    let mut before = rest[..i].split_whitespace().rev();
                    let hour = before.next().is_some_and(|h| h.len() <= 2 && h.parse::<u8>().is_ok_and(|h| h < 24));
                    let said = before.next().is_some_and(|w| w.eq_ignore_ascii_case("time") || w.eq_ignore_ascii_case("at"));
                    let clock = rest[i..].starts_with(':') && said && hour && digits == 2 && rest[i + 1..i + 3].parse::<u8>().is_ok_and(|m| m < 60);
                    let name = name_of(&rest[..i], clock);
                    let name = if name.is_empty() || name.starts_with(|c: char| c.is_ascii_digit()) { "" } else { name };
                    let after = rest[i + 1..].trim_start();
                    let end = after.find(|c: char| c.is_whitespace()).unwrap_or(after.len());
                    let word = &after[..end];
                    let value = number(word);
                    if let Some(v) = value.filter(|_| !name.is_empty()) {
                        out.push((name.into(), None, v));
                    }
                    // "DHT22: temp=23.5": the word behind a label may be a reading of its own, and is then read.
                    rest = if value.is_none() && reading(word) { after } else { after[end..].trim_start() };
                }
            }
            None => match number(p) {
                Some(v) if p.parse::<f64>().is_ok() => {
                    bare += 1;
                    out.push((String::new(), None, v));
                }
                _ => {}
            },
        }
    }
    // A bare number counts only when the whole line is nothing but numbers: else it is a word of a sentence.
    if bare > 0 && bare != parts.len() {
        out.retain(|f| !f.0.is_empty());
    }
    if bare == 0 && out.is_empty() && parts.len() == 1 {
        let words: Vec<&str> = l.split_whitespace().collect();
        if words.len() > 1 && words.iter().all(|w| w.parse::<f64>().is_ok_and(f64::is_finite)) {
            return words.iter().map(|w| (String::new(), None, w.parse().unwrap_or(0.))).collect();
        }
    }
    out
}

/// What Arduino-ESP32 puts before what was printed: "[  1234][I][main.cpp:12] loop(): ". Its numbers are a clock and
/// a line of code.
fn after_arduino_head(l: &str) -> Option<&str> {
    let (clock, r) = l.strip_prefix('[')?.split_once("][")?;
    clock.trim().parse::<u64>().ok()?;
    let (level, r) = r.split_once("][")?;
    if !matches!(level, "V" | "D" | "I" | "W" | "E") {
        return None;
    }
    r.split_once("] ")?.1.split_once("(): ").map(|x| x.1)
}

/// "temp=23.5" or "temp:": a name with its value, or a name whose value comes next. "aa:bb:cc" is neither.
fn reading(word: &str) -> bool {
    word.find(['=', ':']).is_some_and(|i| {
        word.starts_with(|c: char| c.is_alphabetic() || c == '_' || c == '"') && (i + 1 == word.len() || number(&word[i + 1..]).is_some())
    })
}

/// "23.5", "23.5C", "-1e3V", "true": a number with its unit behind it.
fn number(s: &str) -> Option<f64> {
    let s = s.trim().trim_matches(|c: char| c == '"' || c == '\'' || c == '}' || c == ']');
    match s {
        "true" | "on" | "ON" | "HIGH" => return Some(1.),
        "false" | "off" | "OFF" | "LOW" => return Some(0.),
        _ => {}
    }
    let mut end = 0;
    for (i, _) in s.char_indices().map(|(i, c)| (i + c.len_utf8(), c)) {
        if s[..i].parse::<f64>().is_ok_and(f64::is_finite) {
            end = i;
        } else if i > end + 3 {
            break;
        }
    }
    let unit = &s[end..];
    // "12:30:05" and "1.2.3" are no values, and neither is "3rd" of a sentence.
    (end > 0 && unit.chars().count() <= 5 && !unit.starts_with([':', '.', '-', '/', 'x', 'X']) && !unit.contains(|c: char| c.is_ascii_digit() && !matches!(c, '2' | '3'))).then(|| s[..end].parse().ok()).flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(l: &str) -> Vec<(String, f64)> {
        numbers(l).into_iter().map(|f| (f.0, f.2)).collect()
    }

    #[test]
    fn what_people_print_is_read() {
        let is = |l: &str, v: &[(&str, f64)]| assert_eq!(names(l), v.iter().map(|(n, v)| (n.to_string(), *v)).collect::<Vec<_>>(), "{l}");
        is("temp=23.5 hum=40", &[("temp", 23.5), ("hum", 40.)]);
        is("temp: 23.5, hum: 40 %", &[("temp", 23.5), ("hum", 40.)]);
        is("Temperature: 23.5C", &[("Temperature", 23.5)]);
        is("23.5,40,-1e-3", &[("", 23.5), ("", 40.), ("", -0.001)]);
        is("1.0 2.0 3.0", &[("", 1.), ("", 2.), ("", 3.)]);
        is("42", &[("", 42.)]);
        is("a:1\tb:2", &[("a", 1.), ("b", 2.)]);
        is("{\"vbat\": 3.71, \"ok\": true, \"name\": \"x1\"}", &[("vbat", 3.71), ("ok", 1.)]);
        is("I (12345) main: speed=3 m/s", &[("speed", 3.)]);
        is("Motor temp: 40, Room temp: 21", &[("Motor temp", 40.), ("Room temp", 21.)]);
        is("The speed of the left motor is: 12", &[("is", 12.)]);
        is("[sensor] ax=0.01 ay=-0.02", &[("ax", 0.01), ("ay", -0.02)]);
        // Sentences, clocks and versions are none.
        for l in ["Booting version 1.2.3", "Connected to 192.168.1.5", "12:30:05 started", "wait 3 seconds", "", "ready, 3 left", "=5", ">", ">x", ">x:nan:5", ">x:inf:5", "rst:0x1 (POWERON_RESET),boot:0x13", "addr: 0x68"] {
            is(l, &[]);
        }
        assert_eq!(numbers(">temp:1627551892437:23.5§°C|g"), [("temp".into(), Some(1_627_551_892.437), 23.5)]);
        assert_eq!(numbers(">temp:23.5"), [("temp".into(), None, 23.5)]);
    }

    #[test]
    fn pieces_become_lines_and_lines_become_curves() {
        let mut r = Record::default();
        for (i, b) in b"time,temp\r\n1,20.5\r\n2,21\r\n\x1b[32mI ok\x1b[0m\r\nname> ".chunks(3).enumerate() {
            r.take(i as f64, b);
        }
        assert_eq!(r.lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>(), ["time,temp", "1,20.5", "2,21", "I ok"]);
        assert_eq!(r.open(), "name> ");
        assert_eq!(r.channels.iter().map(|c| (c.name.as_str(), c.v.iter().copied().collect::<Vec<_>>())).collect::<Vec<_>>(), [("time", vec![1., 2.]), ("temp", vec![20.5, 21.])]);
        let t = r.csv();
        assert!(t.starts_with("time_s,time,temp\n") && t.lines().count() == 3, "{t}");
        r.sent(9., "help");
        assert!(r.lines.back().unwrap().ours);
        r.take(9.2, b"\n#CD:5a4502000300050000000000\n");
        assert_eq!(r.channels.len(), 2, "a core dump line has no numbers");
        r.mark(9.5, "new firmware, 14:03, commit abc1234");
        let l = r.lines.back().unwrap();
        assert!(l.mark && !l.ours);
        assert_eq!(r.channels.len(), 2, "a mark has no numbers");
        assert!(r.text().ends_with("9.200  #CD:5a4502000300050000000000\n9.500  -- new firmware, 14:03, commit abc1234\n"), "{}", r.text());
        assert!(r.text().starts_with("3.000  time,temp\n"), "{}", r.text());
    }

    fn is(l: &str, v: &[(&str, f64)]) {
        assert_eq!(names(l), v.iter().map(|(n, v)| (n.to_string(), *v)).collect::<Vec<_>>(), "{l}");
    }

    fn channels(r: &Record) -> Vec<(&str, Vec<f64>)> {
        r.channels.iter().map(|c| (c.name.as_str(), c.v.iter().copied().collect())).collect()
    }

    fn after(log: &str) -> Record {
        let mut r = Record::default();
        r.take(1.5, log.as_bytes());
        r
    }

    #[test]
    fn a_label_before_a_reading_does_not_eat_it() {
        is("DHT22: temp=23.5 hum=40", &[("temp", 23.5), ("hum", 40.)]);
        is("Sensor: temp: 23.5", &[("temp", 23.5)]);
        // Arduino-ESP32 puts "[ms][level][file:line] function(): " before what was printed. 12 is a line of code.
        is("[  1234][I][main.cpp:12] loop(): temp=23", &[("temp", 23.)]);
        is("[  1234][E][main.cpp:12] setup(): 23.5,40", &[("", 23.5), ("", 40.)]);
        // A word with colons that is no reading stays one word.
        is("MAC: aa:bb:cc:12", &[]);
        is("time: 12:30:05", &[]);
    }

    #[test]
    fn two_sensors_with_one_unit_or_a_number_are_two_curves() {
        let r = after("Inside (C): 21, Outside (C): 30\n");
        assert_eq!(channels(&r), [("Inside (C)", vec![21.]), ("Outside (C)", vec![30.])]);
        let r = after("Sensor 1: 23.5, Sensor 2: 24.1\n");
        assert_eq!(channels(&r), [("Sensor 1", vec![23.5]), ("Sensor 2", vec![24.1])]);
        is("Sensor 1 (C): 21", &[("Sensor 1 (C)", 21.)]);
        is("Temp [C]: 21", &[("Temp [C]", 21.)]);
        is("{\"Sensor 1\": 23.5}", &[("Sensor 1", 23.5)]);
        // A number in the middle is a value that was printed without a sign: it is no part of a name.
        is("Temp 23 Hum: 40", &[("Hum", 40.)]);
    }

    #[test]
    fn a_time_of_day_is_no_curve() {
        is("Time 12:30", &[]);
        is("Time 12:30:05", &[]);
        is("Sensor 1:23.5", &[("Sensor 1", 23.5)]);
        is("{\"Sensor 1\":23}", &[("Sensor 1", 23.)]);
        is("Sensor 1:23", &[("Sensor 1", 23.)]);
        is("Sensor 1:23C", &[("Sensor 1", 23.)]);
        is("Sensor 1:10,Sensor 2:45", &[("Sensor 1", 10.), ("Sensor 2", 45.)]);
    }

    #[test]
    fn a_boot_log_does_not_name_the_curves() {
        // What the ROM of an ESP32 prints at boot, then two bare numbers of the sketch.
        let r = after("clk_drv:0x00,q_drv:0x00,d_drv:0x00,cs0_drv:0x00,hd_drv:0x00,wp_drv:0x00\n23.5,40\n");
        assert_eq!(channels(&r), [("value 1", vec![23.5]), ("value 2", vec![40.])]);
        // A head names a row only when it has as many names as the row has numbers.
        let r = after("time,temp,hum\n1,20\n");
        assert_eq!(channels(&r), [("value 1", vec![1.]), ("value 2", vec![20.])]);
        let r = after("time,temp\n1,20\n");
        assert_eq!(channels(&r), [("time", vec![1.]), ("temp", vec![20.])]);
    }

    #[test]
    fn the_table_keeps_each_number_with_the_line_it_came_in() {
        // Both lines came in one read, so they have one time. y was printed with x = 2.
        assert_eq!(after("x=1\nx=2 y=9\n").csv(), "time_s,x,y\n1.500000,1,\n1.500000,2,9\n");
        // A board that says its own times puts one moment on two lines: that is one row.
        assert_eq!(after(">a:1000:1\n>b:1000:2\n").csv(), "time_s,a,b\n1.000000,1,2\n");
    }

    #[test]
    fn a_prompt_without_a_newline_is_in_the_log() {
        let mut r = Record::default();
        r.take(2.5, b"boot\nEnter WiFi password: ");
        assert_eq!(r.text(), "2.500  boot\n2.500  Enter WiFi password: \n");
    }

    #[test]
    fn it_can_run_for_days() {
        let mut r = Record::default();
        for i in 0..60_000 {
            r.take(f64::from(i) * 0.01, format!("a={i}\n").as_bytes());
        }
        assert_eq!((r.lines.len(), r.gone, r.channels[0].v.len()), (LINES, 40_000, 60_000));
        assert!((r.rate(&r.channels[0]).unwrap() - 100.).abs() < 0.01);
        // The wrong speed gives rubbish, and no line without an end eats the memory.
        r.take(700., &vec![0xff; 100_000]);
        assert!(r.rest.len() <= LONG && r.lines.len() <= LINES);
        // A board that starts anew with its own clock begins a new curve.
        let mut r = Record::default();
        for t in [1000, 2000, 10] {
            r.take(0., format!(">x:{t}:5\n").as_bytes());
        }
        assert_eq!(r.channels[0].t, [0.01]);
    }
}
