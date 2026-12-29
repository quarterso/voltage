//! `voltage buses CAPTURE EXPECT.csv` (row 110): the bring-up of UART, I2C, SPI and CAN from a capture of a logic analyser. For
//! every device of a table: was it asked, did it answer, is its identity the one of its data sheet, and is the bus free of errors.

use quarter_report::{Answer, Verdict};
use quarter_wave::decode::{self, Kind, Parity};
use quarter_wave::{Track, Waves};

use crate::cmd::verdict;

pub const USAGE: &str = "usage: voltage buses CAPTURE.csv|CAPTURE.vcd EXPECT.csv [--json] [--company NAME] [--to PAGE.html|TABLE.xlsx]... [--force]\n         the state of each bus and each device on it, from the capture of a logic analyser (time in seconds or with its unit in the heading, then a column of 0 and 1 for each wire). EXPECT.csv: Device,Bus,Lines,Rate,Mode,Address,Send,Expect. Bus is i2c, spi, uart or can. Lines names the wires: scl=D0 sda=D1; clk=D2 out=D3 in=D4 select=D5; line=D6. Rate in bit/s for uart and can. Mode is 0 to 3 for spi, and 8N1, 8E1 or 8O1 for uart. Address in hex for i2c (7 bit) and can. Send is what the controller writes first, such as the number of the identity register, and Expect what has to come back, both as hex bytes, xx for a byte that does not matter; for uart Expect is the text that has to be in what was said; exit codes: 0 every device answered as expected, 2 could not run, 3 one did not, 5 something is not in the capture";

/// One turn on an I2C bus: from a start to the next start or stop.
struct Turn {
    read: bool,
    address: u32,
    answered: bool,
    bytes: Vec<u32>,
    /// It has its end, and nothing in it was wrong.
    whole: bool,
}

fn turns(words: &[decode::Word]) -> Vec<Turn> {
    let mut out = vec![];
    let mut now: Option<Turn> = None;
    let mut of_address = false;
    for w in words {
        match w.kind {
            Kind::Start | Kind::Stop => {
                if let Some(mut t) = now.take() {
                    t.whole = w.wrong.is_none();
                    out.push(t);
                }
            }
            Kind::Address => {
                now = Some(Turn { read: w.value & 1 == 1, address: w.value >> 1, answered: false, bytes: vec![], whole: false });
                of_address = true;
            }
            Kind::Answer => {
                if let Some(t) = now.as_mut().filter(|_| of_address) {
                    t.answered = w.value == 1;
                }
                of_address = false;
            }
            Kind::Data => {
                if let Some(t) = now.as_mut() {
                    t.bytes.push(w.value);
                }
            }
            _ => {}
        }
    }
    out.extend(now);
    out
}

/// "9F xx 00" as bytes, None for one that does not matter.
fn bytes(s: &str) -> Result<Vec<Option<u32>>, String> {
    s.split_whitespace().map(|b| match b.trim_start_matches("0x") {
        "xx" | "XX" => Ok(None),
        h if h.len() <= 2 => u32::from_str_radix(h, 16).map(Some).map_err(|_| format!("\"{b}\" is no byte in hex")),
        _ => Err(format!("\"{b}\" is no byte in hex. Write bytes with spaces between them, such as 9F 00")),
    }).collect()
}

fn same(is: &[u32], want: &[Option<u32>]) -> bool {
    is.len() >= want.len() && want.iter().zip(is).all(|(w, i)| w.map_or(true, |w| w == *i))
}

fn hex(b: &[u32]) -> String {
    b.iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(" ")
}

struct Row<'a> {
    name: &'a str,
    lines: Vec<(String, &'a Track)>,
    rate: Option<f64>,
    mode: &'a str,
    address: Option<u32>,
    send: Vec<Option<u32>>,
    expect: &'a str,
}

impl<'a> Row<'a> {
    fn line(&self, name: &str) -> Result<&'a Track, String> {
        self.lines.iter().find(|l| l.0 == name).map(|l| l.1).ok_or_else(|| format!("{}: Lines names no {name}", self.name))
    }

    fn bit(&self, step: f64) -> Result<f64, String> {
        let rate = self.rate.ok_or_else(|| format!("{} needs a Rate", self.name))?;
        let bit = 1. / (rate * step);
        if bit < 4. { Err(format!("{}: the time in the capture is too coarse for {rate} bit/s", self.name)) } else { Ok(bit) }
    }
}

/// What came back each time it was asked, held against what is expected. The controller says how long a read is, so one that is
/// right as far as it goes and ends too early says nothing about the device. `whole` is for frames, whose length the device gives.
fn judge(came: &[Vec<u32>], want: &[Option<u32>], whole: bool) -> (String, Answer) {
    let short = |c: &[u32]| !whole && c.len() < want.len() && same(c, &want[..c.len()]);
    let bad: Vec<&Vec<u32>> = came.iter().filter(|c| !same(c, want) && !short(c)).collect();
    let cut = came.iter().filter(|c| short(c)).count();
    if bad.is_empty() && cut > 0 {
        return never(&format!("{cut} of {} reads have fewer bytes than Expect.", came.len()));
    }
    match bad.first() {
        Some(b) => (format!("{} of {} times something else came back, such as {}", bad.len(), came.len(), if b.is_empty() { "nothing".into() } else { hex(b) }), Answer::Crossed),
        None => (format!("{}, {} times", hex(&came[0][..want.len()]), came.len()), Answer::Held),
    }
}

fn never(why: &str) -> (String, Answer) {
    (String::new(), Answer::NotChecked(why.into()))
}

/// The verdicts of one device: whether the bus is free of errors, whether it answers, and whether it is the right one.
fn device(r: &Row, bus: &str, w: &Waves) -> Result<Vec<Verdict>, String> {
    let mut out = vec![];
    let mut add = |what: &str, (found, answer): (String, Answer)| out.push(verdict(r.name, what, found, answer));
    let clean = |errors: &[&str], all: usize| match errors.first() {
        Some(e) => (format!("{} errors, the first: {e}", errors.len()), Answer::Crossed),
        None if all == 0 => never("Nothing was said on it."),
        None => (format!("{all} pieces read"), Answer::Held),
    };
    let want = if bus == "uart" { vec![] } else { bytes(r.expect).map_err(|e| format!("{}: {e}", r.name))? };
    if bus != "uart" && !want.iter().any(Option::is_some) {
        return Err(format!("{} has no Expect with a byte that matters", r.name));
    }
    match bus {
        "i2c" => {
            let address = r.address.filter(|a| *a < 128).ok_or_else(|| format!("{} needs an Address of 7 bits, 00 to 7F", r.name))?;
            let words = decode::i2c(r.line("scl")?, r.line("sda")?);
            let errors: Vec<&str> = words.iter().filter_map(|w| w.wrong).collect();
            add("bus without errors", clean(&errors, words.len()));
            let all = turns(&words);
            let mine: Vec<&Turn> = all.iter().filter(|t| t.address == address).collect();
            let silent = mine.iter().filter(|t| !t.answered).count();
            add("answers at its address", if mine.is_empty() {
                never("The capture has nobody asking this address.")
            } else if silent == mine.len() {
                (format!("no answer at {address:02X}, {silent} times"), Answer::Crossed)
            } else if silent > 0 {
                never(&format!("No answer {silent} of {} times. A memory that is busy writing does this, and so does a bad connection.", mine.len()))
            } else {
                (format!("{address:02X}, {} times", mine.len()), Answer::Held)
            });
            let mut came = vec![];
            for (k, t) in all.iter().enumerate().filter(|(_, t)| t.address == address && t.read && t.answered && t.whole) {
                let asked = k.checked_sub(1).map(|b| &all[b]).filter(|b| b.address == address && !b.read && b.answered);
                if r.send.is_empty() || asked.is_some_and(|b| b.bytes.len() == r.send.len() && same(&b.bytes, &r.send)) {
                    came.push(t.bytes.clone());
                }
            }
            add("identity as expected", if came.is_empty() { never("The capture has no whole read of it.") } else { judge(&came, &want, false) });
        }
        "spi" => {
            let mode = r.mode.parse::<u8>().ok().filter(|m| *m < 4).ok_or_else(|| format!("{} needs a Mode from 0 to 3", r.name))?;
            let select = r.line("select")?;
            if r.send.is_empty() {
                return Err(format!("{} needs Send: the command that asks for its identity", r.name));
            }
            let words = decode::spi(r.line("clk")?, r.line("out")?, Some(r.line("in")?), Some(select), mode, false);
            // A new select is a new turn.
            let mut talks: Vec<(Option<usize>, Vec<u32>, Vec<u32>)> = vec![];
            for (w, back) in &words {
                let turn = select.at(w.from);
                if talks.last().map_or(true, |t| t.0 != turn) {
                    talks.push((turn, vec![], vec![]));
                }
                if let Some(t) = talks.last_mut() {
                    t.1.push(w.value);
                    t.2.push(*back);
                }
            }
            let came: Vec<Vec<u32>> = talks.iter().filter(|t| same(&t.1, &r.send)).map(|t| t.2[r.send.len()..].to_vec()).collect();
            // SPI has no answer bit: a line with nothing on it reads 00 or FF all the time, whatever is asked.
            let still = words.iter().all(|w| w.1 == 0) || words.iter().all(|w| w.1 == 0xff);
            add("identity as expected", if came.is_empty() {
                never("The capture has no turn that begins with these bytes. Is the mode right?")
            } else if still && judge(&came, &want, false).1 == Answer::Held {
                never("The line from the device never moves in this capture, and a line with no device on it looks the same.")
            } else {
                let (found, answer) = judge(&came, &want, false);
                let dead = came.iter().all(|c| !c.is_empty() && (c.iter().all(|b| *b == 0) || c.iter().all(|b| *b == 0xff)));
                (if dead && answer == Answer::Crossed { format!("{found}. The line from the device never moves") } else { found }, answer)
            });
        }
        "uart" => {
            let parity = match r.mode.to_uppercase().as_str() {
                "" | "8N1" => Parity::None,
                "8E1" => Parity::Even,
                "8O1" => Parity::Odd,
                m => return Err(format!("{}: the Mode {m} is not 8N1, 8E1 or 8O1", r.name)),
            };
            if r.expect.is_empty() {
                return Err(format!("{} has no Expect: a text that the device says", r.name));
            }
            let line = r.line("line")?;
            let words = decode::uart(line, r.bit(w.step)?, 8, parity, false, w.end);
            // The last byte may be cut by the end of the capture, which is no fault of the bus.
            let whole: Vec<&decode::Word> = words.iter().filter(|w| w.wrong != Some("the capture ends before the byte does")).collect();
            let errors: Vec<&str> = whole.iter().filter_map(|w| w.wrong).collect();
            add("bus without errors", clean(&errors, whole.len()));
            let said: String = whole.iter().map(|w| if (32..127).contains(&w.value) { char::from(w.value as u8) } else { ' ' }).collect();
            let short: String = said.chars().take(60).collect();
            add("says what is expected", if whole.is_empty() {
                never("Nothing was said on it.")
            } else if said.contains(r.expect) {
                (format!("\"{}\"", r.expect), Answer::Held)
            } else {
                (format!("\"{short}\""), Answer::Crossed)
            });
        }
        "can" => {
            let id = r.address.ok_or_else(|| format!("{} needs an Address: the identifier of its frame in hex", r.name))?;
            let words = decode::can(r.line("line")?, r.bit(w.step)?);
            let errors: Vec<&str> = words.iter().filter_map(|w| w.wrong).collect();
            add("bus without errors", clean(&errors, words.len()));
            let mut frames: Vec<(u32, Vec<u32>, bool)> = vec![];
            for w in &words {
                match (w.kind, frames.last_mut()) {
                    (Kind::Id, _) => frames.push((w.value, vec![], w.wrong.is_none())),
                    (Kind::Data, Some(f)) => f.1.push(w.value),
                    (_, Some(f)) => f.2 &= w.wrong.is_none(),
                    _ => {}
                }
            }
            let came: Vec<Vec<u32>> = frames.into_iter().filter(|f| f.0 == id && f.2).map(|f| f.1).collect();
            add("sends what is expected", if came.is_empty() { never("The capture has no whole frame with this identifier.") } else { judge(&came, &want, true) });
        }
        b => return Err(format!("{}: the bus \"{b}\" is not i2c, spi, uart or can", r.name)),
    }
    Ok(out)
}

pub fn run(args: Vec<String>) -> Result<i32, String> {
    let (files, _, opts) = crate::cmd::split(args.into_iter(), USAGE, &[])?;
    let [capture, expect] = files.as_slice() else { return Err(USAGE.into()) };
    let bytes_of = quarter_report::read_file(capture, crate::csv::LARGEST_CAPTURE).map_err(|e| format!("{capture} was not opened: {e}"))?;
    let waves = if capture.to_lowercase().ends_with(".vcd") { Waves::vcd(&bytes_of[..]) } else { Waves::table(&String::from_utf8_lossy(&bytes_of)) }.map_err(|e| format!("{capture} was not read: {e}"))?;
    let known = ["device", "bus", "lines", "rate", "mode", "address", "send", "expect"];
    let table = crate::table::read(expect, &known, &["device", "bus", "lines", "expect"])?;
    let mut verdicts = vec![];
    let mut seen = std::collections::BTreeSet::new();
    for row in &table.rows {
        let get = |c: &str| table.get(row, c);
        let name = get("device");
        if name.is_empty() || !seen.insert(name.to_lowercase()) {
            return Err(format!("{expect}: a row has no Device, or {name} has two rows"));
        }
        let mut lines = vec![];
        for pair in get("lines").split_whitespace() {
            let (role, wire) = pair.split_once('=').ok_or_else(|| format!("{expect}: {name}: \"{pair}\" is not written as scl=D0"))?;
            let all: Vec<usize> = (0..waves.signals.len()).filter(|i| waves.signals[*i].name.eq_ignore_ascii_case(wire) || waves.path(*i).eq_ignore_ascii_case(wire)).collect();
            let [one] = all.as_slice() else { return Err(format!("{capture} has {} wires called {wire}", all.len())) };
            if waves.track(*one).wide != 1 {
                return Err(format!("{capture}: {wire} is more than one wire"));
            }
            lines.push((role.to_lowercase(), waves.track(*one)));
        }
        let address = match get("address").trim_start_matches("0x") {
            "" => None,
            a => Some(u32::from_str_radix(a, 16).map_err(|_| format!("{expect}: {name}: the Address \"{a}\" is not in hex"))?),
        };
        let rate = crate::cmd::number(expect, name, "Rate", get("rate"))?;
        if rate.is_some_and(|r| r <= 0.) {
            return Err(format!("{expect}: {name}: the Rate is not above 0"));
        }
        let r = Row { name, lines, rate, mode: get("mode"), address, send: bytes(get("send")).map_err(|e| format!("{expect}: {name}: {e}"))?, expect: get("expect") };
        verdicts.extend(device(&r, &get("bus").to_lowercase(), &waves).map_err(|e| format!("{expect}: {e}"))?);
    }
    let summary = format!("{} devices in a capture of {:.6} s.", table.rows.len(), waves.end as f64 * waves.step);
    let mut r = crate::rows_b::report("Bring-up of the buses", &opts, summary, "Device", verdicts);
    if let Some(d) = &waves.doubt {
        r.skipped.push((capture.clone(), d.clone()));
    }
    if crate::work::cut_off(&bytes_of).is_some() {
        r.skipped.push((format!("the end of {capture}"), "its last line has no line break, as in a file that was cut off".into()));
    }
    r.how = vec!["Every time the capture asks a device for its identity counts, and one other answer is a fail.".into()];
    r.sources = vec![crate::cmd::source(capture, &bytes_of), crate::cmd::source(expect, &table.bytes)];
    r.last_word = "Read from levels of 0 and 1: how clean the edges are, the voltages, and set-up and hold times are for a scope. An SPI bus has no error check of its own. Only what is in the capture was looked at, sampled at least four times for each bit.".into();
    crate::cmd::finish(&opts, &r, "")
}
