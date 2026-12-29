//! `voltage soak STEPS.csv --cycles N --log LOG.csv` (row 119): instruments on the network driven with SCPI, over and over: supplies
//! switched, meters read, every reading written to a log with its time and held against its limits.
//!
//! A raw socket, as most bench instruments offer on port 5025: a command is a line, and one with a question mark is answered with
//! a line. When an answer does not come, the run ends: a late one would be taken for the answer to the next question. The steps
//! marked `end` are sent in any case, so that an output does not stay on.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

use quarter_report::{Answer, Verdict};

use crate::cmd::{number, verdict};

pub const USAGE: &str = "usage: voltage soak STEPS.csv --cycles N --log LOG.csv [--every SECONDS] [--timeout SECONDS] [--json] [--company NAME] [--to PAGE.html|TABLE.xlsx]... [--force]\n         drives instruments on the network with SCPI, writes every reading to a new log, and holds it against its limits. STEPS.csv: Step,At,Send,When,Wait ms,Least,Most,Unit. At is the instrument as address:port, such as 192.168.1.20:5025; Send is the command, and one with a ? is a reading; When is start, cycle or end: once before, in every cycle, once after, also when the run stopped early. Wait is the time after the step. After every command at the start, and after every cycle, each instrument is asked for its errors with SYST:ERR?. It sends what you wrote to real instruments: check voltages and current limits first. Ctrl+C ends it without the end steps; exit codes: 0 every reading was inside its limits, 2 could not run, 3 one was not, 5 it did not run to its end";

/// The longest answer, in bytes.
const MOST: u64 = 65_536;

struct Step {
    name: String,
    at: String,
    send: String,
    when: String,
    wait: Duration,
    least: Option<f64>,
    most: Option<f64>,
    unit: String,
}

impl Step {
    fn asks(&self) -> bool {
        self.send.contains('?')
    }
}

struct Instrument {
    from: BufReader<TcpStream>,
    /// An answer did not come as it should: whatever comes now may belong to an earlier question.
    lost: bool,
}

impl Instrument {
    fn open(at: &str, timeout: Duration) -> Result<Instrument, String> {
        let no = |e: std::io::Error| format!("{at} was not reached: {e}");
        let place = at.to_socket_addrs().map_err(no)?.next().ok_or_else(|| format!("{at} is no address"))?;
        let s = TcpStream::connect_timeout(&place, timeout).map_err(no)?;
        s.set_read_timeout(Some(timeout)).and_then(|()| s.set_write_timeout(Some(timeout))).and_then(|()| s.set_nodelay(true)).map_err(no)?;
        Ok(Instrument { from: BufReader::new(s), lost: false })
    }

    fn send(&mut self, what: &str) -> Result<(), String> {
        self.from.get_mut().write_all(format!("{what}\n").as_bytes()).map_err(|e| format!("\"{what}\" was not sent: {e}"))
    }

    fn ask(&mut self, what: &str) -> Result<String, String> {
        if self.lost {
            return Err(format!("\"{what}\" was not asked: an answer before it did not come, and could be taken for this one"));
        }
        self.lost = true;
        self.send(what)?;
        let mut line = vec![];
        (&mut self.from).take(MOST).read_until(b'\n', &mut line).map_err(|e| format!("no answer to \"{what}\": {e}"))?;
        if line.last() != Some(&b'\n') {
            return Err(format!("the answer to \"{what}\" has no end"));
        }
        if !self.from.buffer().is_empty() {
            return Err(format!("more than one line came back for \"{what}\""));
        }
        self.lost = false;
        Ok(String::from_utf8_lossy(&line).trim().to_string())
    }

    /// The first error of its list. 0 in front means that there is none: `+0,"No error"` from Keysight, `0,"No error"` from
    /// Rohde & Schwarz, and `0  No Error`, without a comma, from the small supplies of Siglent.
    fn error(&mut self) -> Result<Option<String>, String> {
        let e = self.ask("SYST:ERR?")?;
        let none = e.split(|c: char| c == ',' || c.is_whitespace()).next().and_then(|n| n.parse::<i64>().ok()) == Some(0);
        Ok(if none { None } else { Some(e) })
    }
}

/// What one step read over all cycles.
#[derive(Default)]
struct Readings {
    count: usize,
    low: Option<(f64, usize)>,
    high: Option<(f64, usize)>,
    /// The cycles in which it was no number: an overload, or words.
    odd: Vec<usize>,
}

fn steps(path: &str) -> Result<(Vec<Step>, Vec<u8>), String> {
    let known = ["step", "at", "send", "when", "wait ms", "least", "most", "unit"];
    let t = crate::table::read(path, &known, &["step", "at", "send", "when"])?;
    let mut out: Vec<Step> = vec![];
    for r in &t.rows {
        let get = |c: &str| t.get(r, c).to_string();
        let name = get("step");
        if name.is_empty() || out.iter().any(|s| s.name.eq_ignore_ascii_case(&name)) {
            return Err(format!("{path}: a row has no Step, or {name} has two rows"));
        }
        let cell = |c: &str| number(path, &name, c, t.get(r, c));
        let s = Step { at: get("at"), send: get("send"), when: get("when").to_lowercase(), wait: Duration::from_secs_f64(cell("wait ms")?.unwrap_or(0.).clamp(0., 86_400_000.) / 1e3), least: cell("least")?, most: cell("most")?, unit: get("unit"), name };
        if !["start", "cycle", "end"].contains(&s.when.as_str()) {
            return Err(format!("{path}: {}: When is start, cycle or end", s.name));
        }
        if s.at.is_empty() || s.send.is_empty() || s.send.contains(['\n', '\r']) {
            return Err(format!("{path}: {} needs At and Send, in one line", s.name));
        }
        // An answer that nobody reads would be taken for that of the next question.
        if s.send.matches('?').count() > 1 || s.asks() && s.send.contains(';') {
            return Err(format!("{path}: {}: a question stands alone, without ; and a second question", s.name));
        }
        if (s.least.is_some() || s.most.is_some()) && !s.asks() {
            return Err(format!("{path}: {} has a limit and reads nothing", s.name));
        }
        if s.least.zip(s.most).is_some_and(|(a, b)| a > b) {
            return Err(format!("{path}: {}: Least is above Most", s.name));
        }
        out.push(s);
    }
    if !out.iter().any(|s| s.when == "cycle") {
        return Err(format!("{path} has no step for every cycle"));
    }
    Ok((out, t.bytes))
}

struct Run<'a> {
    all: &'a [Step],
    open: BTreeMap<String, Instrument>,
    read: BTreeMap<String, Readings>,
    log: std::fs::File,
    began: Instant,
}

impl Run<'_> {
    fn write(&mut self, cycle: usize, name: &str, what: &str) -> Result<(), String> {
        let l = crate::answers::line(&[&format!("{:.3}", self.began.elapsed().as_secs_f64()), &cycle.to_string(), name, what]);
        self.log.write_all(l.as_bytes()).map_err(|e| format!("the log was not written: {e}"))
    }

    fn step(&mut self, s: &Step, cycle: usize) -> Result<(), String> {
        let i = self.open.get_mut(&s.at).ok_or_else(|| format!("{} is not open", s.at))?;
        if s.asks() {
            let said = i.ask(&s.send).map_err(|e| format!("{}: {e}", s.name))?;
            self.write(cycle, &s.name, &said)?;
            let r = self.read.entry(s.name.clone()).or_default();
            r.count += 1;
            // 9.9E37 is what SCPI writes for an overload, and 9.91E37 for no number.
            match said.parse::<f64>().ok().filter(|v| v.is_finite() && v.abs() < 9.8e37) {
                Some(v) => {
                    r.low = r.low.filter(|l| l.0 <= v).or(Some((v, cycle)));
                    r.high = r.high.filter(|h| h.0 >= v).or(Some((v, cycle)));
                }
                None => r.odd.push(cycle),
            }
        } else {
            i.send(&s.send).map_err(|e| format!("{}: {e}", s.name))?;
            self.write(cycle, &s.name, &s.send)?;
        }
        std::thread::sleep(s.wait);
        Ok(())
    }

    fn part(&mut self, when: &str, cycle: usize) -> Result<(), String> {
        let all = self.all;
        for s in all.iter().filter(|s| s.when == when) {
            self.step(s, cycle)?;
            // A current limit that was refused must not be followed by the step that switches the output on.
            if when == "start" && !s.asks() {
                if let Some(e) = self.open.get_mut(&s.at).map(|i| i.error()).transpose()?.flatten() {
                    return Err(format!("{}: {} reports an error: {e}", s.name, s.at));
                }
            }
        }
        let mut wrong = None;
        for (at, i) in &mut self.open {
            if let Some(e) = i.error()? {
                wrong = Some(format!("{at} reports an error: {e}"));
                break;
            }
        }
        wrong.map_or(Ok(()), Err)
    }
}

pub fn run(args: Vec<String>) -> Result<i32, String> {
    let (files, own, opts) = crate::cmd::split(args.into_iter(), USAGE, &["--cycles", "--log", "--every", "--timeout"])?;
    let ([file], Some(cycles), Some(log)) = (files.as_slice(), own.get("--cycles"), own.get("--log")) else { return Err(USAGE.into()) };
    let cycles = cycles.parse::<usize>().ok().filter(|n| *n > 0).ok_or("--cycles is a whole number above 0")?;
    let seconds = |k: &str| crate::rows_b::positive(&own, k).map(|v| v.map(|v| Duration::from_secs_f64(v.min(86_400.))));
    let (every, timeout) = (seconds("--every")?.unwrap_or_default(), seconds("--timeout")?.unwrap_or(Duration::from_secs(5)));
    let (all, bytes) = steps(file)?;
    // Everything that can go wrong before an output is switched on goes wrong here.
    let mut open = BTreeMap::new();
    let mut who = vec![];
    for s in &all {
        if !open.contains_key(&s.at) {
            let mut i = Instrument::open(&s.at, timeout)?;
            who.push((s.at.clone(), i.ask("*IDN?").map_err(|e| format!("{}: {e}", s.at))?));
            // Errors from before are not of this run.
            let mut left = 100;
            while let Some(e) = i.error().map_err(|e| format!("{}: {e}", s.at))? {
                left -= 1;
                if left == 0 {
                    return Err(format!("{} goes on reporting errors: {e}", s.at));
                }
            }
            open.insert(s.at.clone(), i);
        }
    }
    let mut out = std::fs::OpenOptions::new().write(true).create_new(true).open(log).map_err(|e| format!("{log} was not made: {e}. Nothing was switched. Name a new file"))?;
    out.write_all(b"Seconds,Cycle,Step,Reading\n").map_err(|e| format!("{log} was not written: {e}"))?;
    let mut run = Run { all: &all, open, read: BTreeMap::new(), log: out, began: Instant::now() };
    let mut done = 0;
    let mut stopped = run.part("start", 0).err();
    while stopped.is_none() && done < cycles {
        let from = Instant::now();
        match run.part("cycle", done + 1) {
            Ok(()) => done += 1,
            Err(e) => stopped = Some(e),
        }
        if done < cycles && stopped.is_none() {
            std::thread::sleep(every.saturating_sub(from.elapsed()));
        }
    }
    // Each on its own: one that fails does not keep the others from being sent. An instrument that did not answer may still listen.
    let mut verdicts: Vec<Verdict> = vec![];
    for s in all.iter().filter(|s| s.when == "end") {
        let sent = run.step(s, done);
        verdicts.push(match sent {
            Ok(()) => verdict(&s.name, "was sent at the end", s.send.as_str(), Answer::Held),
            Err(e) if s.asks() => verdict(&s.name, "was read at the end", "", Answer::NotChecked(format!("{e}."))),
            Err(e) => verdict(&s.name, "was sent at the end", format!("{e}. Look at the instrument and switch it off by hand"), Answer::Crossed),
        });
    }
    let last: Vec<String> = run.open.iter_mut().filter_map(|(at, i)| if stopped.is_none() { i.error().unwrap_or_else(Some).map(|e| format!("{at}: {e}")) } else { None }).collect();
    let end = match (&stopped, last.first()) {
        (Some(e), _) => (format!("{done} of {cycles} cycles"), Answer::NotChecked(format!("It stopped: {e}."))),
        (None, Some(e)) => (format!("{done} cycles"), Answer::NotChecked(format!("An error after the end steps: {e}."))),
        _ => (format!("{done} cycles in {:.0} s", run.began.elapsed().as_secs_f64()), Answer::Held),
    };
    verdicts.push(verdict("Run", format!("{cycles} cycles without an error of an instrument"), end.0, end.1));
    let none = Readings::default();
    for s in all.iter().filter(|s| s.least.is_some() || s.most.is_some()) {
        let r = run.read.get(&s.name).unwrap_or(&none);
        let hold = |v: f64| quarter_report::limits::hold(v, 0., s.least, s.most, "");
        // A run that stopped did not read it in every cycle.
        let due = if s.when == "cycle" { cycles } else { 1 };
        let shown = |v: f64| quarter_report::beside(v, &s.least.into_iter().chain(s.most).collect::<Vec<_>>(), &s.unit);
        let bad = [r.low, r.high].into_iter().flatten().find(|x| hold(x.0) == Answer::Crossed);
        let (value, found, answer) = match (bad, r.low.zip(r.high)) {
            (Some((v, c)), _) => (Some(v), format!("{}, in cycle {c}", shown(v)), Answer::Crossed),
            (None, Some((l, h))) if r.odd.is_empty() && r.count >= due => {
                // The one that is nearer to its limit.
                let room = |v: f64| s.least.map(|x| v - x).into_iter().chain(s.most.map(|x| x - v)).fold(f64::INFINITY, f64::min);
                (Some(if room(l.0) <= room(h.0) { l.0 } else { h.0 }), format!("{} to {}, {} readings", shown(l.0), shown(h.0), r.count), Answer::Held)
            }
            _ => (None, format!("{} readings", r.count), Answer::NotChecked(match r.odd.first() {
                Some(c) => format!("{} readings were no number, the first in cycle {c}.", r.odd.len()),
                None if r.count > 0 => format!("It was read {} times, and it was to be read {due} times.", r.count),
                None => "It was never read.".into(),
            })),
        };
        verdicts.push(Verdict { place: vec![s.name.clone()], what: "in every cycle".into(), value, found, least: s.least, most: s.most, unit: s.unit.clone(), answer });
    }
    let instruments: String = who.iter().map(|(at, w)| format!("{at}: {w}\n")).collect();
    let mut r = crate::rows_b::report("Soak run with instruments", &opts, format!("{done} of {cycles} cycles, {} instruments. Every reading is in {log}.", who.len()), "Step", verdicts);
    r.settings = who;
    r.sources = vec![crate::cmd::source(file, &bytes)];
    if let Ok(b) = quarter_report::read_file(log, crate::csv::LARGEST_CAPTURE) {
        r.sources.push(crate::cmd::source(log, &b));
    }
    r.last_word = "Readings are held against the limits as the instrument gave them: how far the instrument itself may be off is not in it. Only instruments with a raw SCPI socket are spoken to, not USB or GPIB.".into();
    let words = format!("{}\n{}\n{}{instruments}", r.headline(), r.summary, crate::cmd::lines(&r));
    let json = serde_json::json!({"headline": r.headline(), "exit_code": r.exit_code(), "cycles": done, "rows": r.verdicts.iter().map(|v| serde_json::json!({"step": v.place.join(" "), "what": v.what, "value": v.value, "found": v.found, "verdict": v.answer.word(), "why": v.answer.why()})).collect::<Vec<_>>()});
    opts.end(&r, &words, &json)
}
