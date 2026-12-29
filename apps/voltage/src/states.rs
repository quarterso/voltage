//! `voltage states FOLDER`: the rails and the current of a board in each of its low-power states, from captures that hold one
//! or several of them. `states.txt` beside the captures says from when to when the board was in which state, and what holds there.
//!
//! accuracy 1 %
//! state Sleep: board.csv from 10 ms to 50 ms
//! 3V3 mean 3.2..3.4 V
//! I(BAT) mean <= 20 uA
//! state Deep sleep: deep.csv
//! 3V3 mean 3.2..3.4 V
//! I(BAT) mean <= 2 uA
//!
//! A state has to have a limit in volts and one in amperes: a sleep current with a rail that fell over is no sleep state.

use std::path::{Path, PathBuf};

use quarter_report::{Answer, Cell, Part, Report, Source, Table, Verdict, text};
use serde_json::json;

use crate::bench::{self, Bench, What};
use crate::units::exact_enough;

pub const FILE: &str = "states.txt";
pub const USAGE: &str = "usage: voltage states FOLDER [--to FILE.html|.xlsx]... [--force] [--json]\n         the rails and the current of each low-power state. states.txt beside the captures has a line for each state, such as `state Sleep: board.csv from 10 ms to 50 ms`, and under it limits as in limits.txt, one in V and one in A at the least: `3V3 mean 3.2..3.4 V`, `I(BAT) mean <= 20 uA`. Lines before the first state, such as `accuracy 1 %`, hold for all; exit 3 when a limit failed, 5 when something was not checked, 2 refused";

#[derive(Debug, Clone, PartialEq)]
pub struct State {
    pub name: String,
    pub file: String,
    /// In seconds of the capture. None is the whole of it.
    pub time: Option<(f64, f64)>,
    pub limits: String,
}

/// "10 ms", in seconds.
fn moment(s: &str) -> Result<f64, String> {
    let s = s.trim();
    let digits = s.find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | '-' | '+' | 'e' | 'E'))).unwrap_or(s.len());
    let (n, u) = s.split_at(digits);
    let k = match u.trim() { "s" => 1., "ms" => 1e-3, "us" | "µs" | "μs" => 1e-6, "ns" => 1e-9, "min" => 60., _ => return Err(format!("\"{s}\" is not a time with its unit, such as 10 ms")) };
    n.parse::<f64>().ok().filter(|v| v.is_finite()).map(|v| v * k).ok_or_else(|| format!("\"{s}\" is not a time, such as 10 ms"))
}

pub fn read(text: &str) -> Result<Vec<State>, String> {
    let (mut shared, mut out) = (String::new(), Vec::<State>::new());
    let count = text.lines().count();
    for (i, line) in text.trim_start_matches('\u{feff}').lines().enumerate() {
        let t = line.trim();
        let rest = t.get(..5).filter(|w| w.eq_ignore_ascii_case("state")).map(|_| &t[5..]).filter(|r| r.starts_with(char::is_whitespace));
        let Some(rest) = rest else {
            let to = out.last_mut().map_or(&mut shared, |s| &mut s.limits);
            *to += line;
            if i + 1 < count || text.ends_with('\n') {
                to.push('\n');
            }
            continue;
        };
        let bad = |why: &str| format!("line {}, \"{t}\": {why}", i + 1);
        let (name, rest) = rest.split_once(':').ok_or_else(|| bad("write it as: state Sleep: board.csv from 10 ms to 50 ms"))?;
        let (file, time) = match rest.split_once(" from ") {
            None => (rest.trim(), None),
            Some((f, w)) => {
                let (a, b) = w.split_once(" to ").ok_or_else(|| bad("a time goes from one moment to another: from 10 ms to 50 ms"))?;
                let (a, b) = (moment(a).map_err(|e| bad(&e))?, moment(b).map_err(|e| bad(&e))?);
                if b <= a {
                    return Err(bad("it ends before it begins"));
                }
                (f.trim(), Some((a, b)))
            }
        };
        let name = name.trim();
        if name.is_empty() || file.is_empty() {
            return Err(bad("a state has a name and a file"));
        }
        if out.iter().any(|s| s.name.eq_ignore_ascii_case(name)) {
            return Err(bad("this state stands there twice"));
        }
        if let Some(o) = out.iter().find(|s| s.file.eq_ignore_ascii_case(file) && match (s.time, time) { (Some(a), Some(b)) => a.0 < b.1 && b.0 < a.1, _ => true }) {
            return Err(bad(&format!("it lies over {} in the same capture, and a board is in one state at a time", o.name)));
        }
        out.push(State { name: name.into(), file: file.into(), time, limits: String::new() });
    }
    if out.is_empty() {
        return Err("it has no line such as: state Sleep: board.csv from 10 ms to 50 ms".into());
    }
    out.iter_mut().for_each(|s| s.limits = format!("{shared}{}", s.limits));
    Ok(out)
}

pub struct Held {
    pub state: State,
    pub bench: Option<Bench>,
    pub verdicts: Vec<Verdict>,
}

pub struct States {
    pub folder: String,
    pub held: Vec<Held>,
    pub not_read: Vec<String>,
    pub sources: Vec<Source>,
    pub notes: Vec<String>,
    /// The readers of its captures that no real file has proven.
    pub unproven: Vec<(String, String)>,
    pub accuracy: bool,
}

pub fn states(folder: &Path) -> Result<States, String> {
    let bytes = quarter_report::read_file(folder.join(FILE), crate::csv::LARGEST_CAPTURE).map_err(|e| if e.kind() == std::io::ErrorKind::NotFound { format!("There is no {FILE} beside the captures. {USAGE}") } else { format!("{FILE} was not opened: {e}") })?;
    let list = read(&String::from_utf8(bytes).map_err(|_| format!("{FILE} is not a UTF-8 file"))?).map_err(|e| format!("{FILE}: {e}"))?;
    if let Some(s) = list.last() {
        bench::last_limit_open(&s.limits)?;
    }
    let whole = bench::read(folder)?;
    let mut held = vec![];
    let mut accuracy = true;
    for state in list {
        let ask = bench::limits(&state.limits).map_err(|e| format!("{FILE}, state {}: the limits have errors, so nothing was checked:\n{e}", state.name))?;
        accuracy &= ask.accuracy > 0.;
        let limits = ask.limits.all.clone();
        let no = |why: String, what: String| Verdict { place: vec![state.name.clone(), state.file.clone(), String::new()], what, value: None, found: String::new(), least: None, most: None, unit: String::new(), answer: Answer::NotChecked(why) };
        let at = whole.files.iter().position(|f| f.name.eq_ignore_ascii_case(&state.file));
        let cut = match at {
            None => Err(format!("There is no capture {} in the folder.", state.file)),
            Some(i) => match (&whole.files[i].refused, state.time) {
                (Some(e), _) => Err(format!("It was not read: {e}.")),
                (None, Some(_)) if !whole.files[i].timed || whole.files[i].assumed => Err("The file gives no time, or no unit for it, so no state can be cut out of it.".into()),
                (None, Some(_)) if whole.files[i].time_differs().is_some() => Err(whole.files[i].time_differs().unwrap_or_default().to_string()),
                (None, Some((a, b))) => whole.window(i, a, b).ok_or_else(|| {
                    let t = &whole.files[i].time;
                    format!("The capture goes from {} to {}, and the state from {} to {}. It does not hold the whole state.", text(t[0], "s"), text(t[t.len() - 1], "s"), text(a, "s"), text(b, "s"))
                }),
                (None, None) => {
                    let mut b = Bench { files: vec![whole.files[i].clone()], ..Bench::default() };
                    b.rows = whole.rows.iter().filter(|r| r.file == i).map(|r| bench::Row { file: 0, ..r.clone() }).collect();
                    Ok(b)
                }
            },
        };
        let mut verdicts = vec![];
        let bench = match cut {
            Err(why) => {
                if limits.is_empty() {
                    verdicts.push(no(why.clone(), "State".into()));
                }
                verdicts.extend(limits.iter().map(|l| Verdict { place: vec![state.name.clone(), state.file.clone(), l.of.clone()], least: l.least, most: l.most, unit: l.unit.clone(), ..no(why.clone(), crate::bench_out::named(l)) }));
                None
            }
            Ok(mut b) => {
                b.hold(ask);
                verdicts.extend(crate::bench_out::verdicts(&b).into_iter().map(|(_, mut v)| { v.place.insert(0, state.name.clone()); v }));
                Some(b)
            }
        };
        for (unit, what, how) in [("V", "Rails", "3V3 mean 3.2..3.4 V"), ("A", "Current", "I(BAT) mean <= 20 uA")] {
            if !limits.iter().any(|l| l.unit == unit) {
                verdicts.push(no(format!("There is no limit in {unit} for this state. Add one under it, such as: {how}"), what.into()));
            }
        }
        held.push(Held { state, bench, verdicts });
    }
    let used = |f: &bench::File| held.iter().any(|h| h.state.file.eq_ignore_ascii_case(&f.name));
    let not_read = whole.files.iter().filter(|f| !used(f)).map(|f| format!("{}: no state of {FILE} is in it.", f.name)).collect();
    let sources = whole.files.iter().filter(|f| !f.sha256.is_empty() && used(f)).map(|f| Source { name: f.name.clone(), sha256: f.sha256.clone() }).collect();
    let mut notes: Vec<String> = whole.files.iter().filter(|f| used(f)).flat_map(|f| f.notes.iter().map(|n| format!("{}: {n}", f.name))).collect();
    // What to look at before a PASS is trusted.
    for h in &held {
        notes.extend(h.bench.iter().flat_map(crate::bench_out::warnings).map(|(f, w)| format!("{}, {f}: {w}", h.state.name)));
    }
    let unproven = crate::proof::once(whole.files.iter().filter(|f| f.refused.is_none() && used(f)).filter_map(|f| f.unproven.as_ref()));
    Ok(States { folder: whole.folder.clone(), held, not_read, sources, notes, unproven, accuracy })
}

impl States {
    pub fn report(&self, company: &str) -> Report {
        let simple = self.held.iter().filter_map(|h| h.bench.as_ref()).any(|b| b.rule == bench::Rule::Simple);
        let rule = if simple { bench::Rule::Simple } else { bench::Rule::Strict };
        let mut r = Report {
            title: format!("Low-power states of {}", self.folder),
            company: company.into(),
            made_by: format!("Voltage {}", env!("CARGO_PKG_VERSION")),
            date: quarter_report::today(),
            summary: format!("{} state{}.", self.held.len(), if self.held.len() == 1 { "" } else { "s" }),
            places: vec!["State".into(), "File".into(), "Channel".into()],
            verdicts: self.held.iter().flat_map(|h| h.verdicts.clone()).collect(),
            margins: true,
            aside: self.not_read.clone(),
            limits: self.held.iter().filter_map(|h| h.bench.as_ref()).map(|b| b.limits.all.len()).sum(),
            how: vec![
                format!("{FILE} says when the board was in which state. The captures do not show that the firmware really was in it."),
                "Every value is measured in the time of its state only. The step of the converter and the accuracy of the scope are those of the whole capture: a small sleep current beside a high peak was measured on the range of the peak, and is Not checked when the limit lies within that uncertainty.".into(),
                if self.accuracy { "The uncertainty includes the ADC steps and the accuracy that was given.".into() } else { "The uncertainty includes only the ADC steps. Add a line such as accuracy 3 % for the scope and its probe.".into() },
                rule.says().into(),
            ],
            sources: self.sources.clone(),
            last_word: "This report shows what the captures contain. Whether the states are acceptable is the engineer's decision.".into(),
            unproven: self.unproven.clone(),
            ..Report::default()
        };
        r.parts.push(Part::Table(self.table()));
        if !self.notes.is_empty() {
            r.parts.push(Part::Head("Notes of the captures".into()));
            r.parts.push(Part::List(self.notes.clone()));
        }
        r
    }

    /// Every rail and current of every state, also those without a limit.
    fn rows(&self) -> Vec<(String, String, String, [Option<f64>; 3])> {
        self.held.iter().flat_map(|h| h.bench.iter().flat_map(move |b| b.rows.iter().map(move |r| (h.state.name.clone(), r.channel.clone(), r.unit.clone(), [What::Mean, What::Lowest, What::Highest].map(|w| bench::value(w, r, &b.files[0]).ok()))))).collect()
    }

    fn table(&self) -> Table {
        Table {
            title: "Rails and current of each state".into(),
            head: ["State", "Channel", "Mean", "Lowest", "Highest"].map(String::from).into(),
            rows: self.rows().into_iter().map(|(s, c, u, v)| [Cell::from(s), Cell::from(c)].into_iter().chain(v.map(|v| v.map_or(Cell::Empty, |v| Cell::Text(exact_enough(v, &u))))).collect()).collect(),
        }
    }

    pub fn words(&self) -> String {
        let r = self.report("");
        let mut s = format!("{}\n{}\n", r.headline(), r.summary);
        for (state, channel, unit, v) in self.rows() {
            let [mean, lo, hi] = v.map(|v| v.map_or("not measured".into(), |v| exact_enough(v, &unit)));
            s += &format!("{state}: {channel} mean {mean}, {lo} to {hi}\n");
        }
        s += &crate::cmd::lines(&r);
        self.not_read.iter().for_each(|n| s += &format!("[not used]    {n}\n"));
        self.notes.iter().for_each(|n| s += &format!("[note]        {n}\n"));
        s
    }

    pub fn json(&self) -> serde_json::Value {
        let r = self.report("");
        json!({
            "made_by": r.made_by, "headline": r.headline(), "exit_code": r.exit_code(),
            "states": self.held.iter().map(|h| json!({"name": h.state.name, "file": h.state.file, "from_s": h.state.time.map(|t| t.0), "to_s": h.state.time.map(|t| t.1), "checks": h.verdicts.iter().map(|v| json!({"channel": v.place[2], "what": v.what, "value": v.value, "found": v.found, "least": v.least, "most": v.most, "unit": v.unit, "verdict": v.answer.word(), "why": v.answer.why()})).collect::<Vec<_>>()})).collect::<Vec<_>>(),
            "measured": self.rows().into_iter().map(|(s, c, u, [mean, lo, hi])| json!({"state": s, "channel": c, "unit": u, "mean": mean, "lowest": lo, "highest": hi})).collect::<Vec<_>>(),
            "not_used": self.not_read, "notes": self.notes,
        })
    }
}

pub fn cli(args: impl Iterator<Item = String>) -> i32 {
    crate::cmd::code(command(args))
}

fn command(mut args: impl Iterator<Item = String>) -> Result<i32, String> {
    let (mut folder, mut o) = (None::<PathBuf>, crate::cmd::Opts::default());
    while let Some(a) = args.next() {
        if o.take(&a, &mut args)? {
            continue;
        }
        if a.starts_with("--") || folder.is_some() {
            return Err(format!("\"{a}\" is not known here. {USAGE}"));
        }
        folder = Some(std::path::absolute(&a).unwrap_or_else(|_| a.into()));
    }
    let s = states(&folder.ok_or(USAGE)?)?;
    o.end(&s.report(&o.company), &s.words(), &s.json())
}
