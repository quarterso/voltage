//! A folder of captures from a scope: every channel measured, held against limits, as one table and one page.
//!
//! A limit is one line, written as people say it: `CH1 highest <= 3.6 V` ([`quarter_report::limits`]).
//!
//! What cannot be judged is "not checked", with the reason, and never passes: a file that was cut off, a sample that the
//! scope clipped, a curve that reaches the end of the converter, a time from a file without one, a file without the channel.
//! Nor is a value called that is closer to its limit than the file can tell: a scope writes voltages in steps, and its own
//! readout can be two of them away from its own file.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use quarter_report::door::STOPPED;
use quarter_report::gaps;
use quarter_report::limits::{fits, Known, Limit, Limits};
pub use quarter_report::Answer;

use crate::measure::{self, Edge, Measured};
use crate::{csv, scope};

/// The file beside the captures that keeps their limits.
pub const LIMITS: &str = "limits.txt";
/// The file beside the captures that keeps the three lines of the report: the equipment, the operator and the unit.
pub const SETUP: &str = "setup.txt";

/// What a person fills once for a folder, and the report carries: which scope and probe, who measured, which board.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Setup {
    pub equipment: String,
    pub operator: String,
    pub unit: String,
}

impl Setup {
    /// "Equipment: Rigol DS1054Z, probe PP510". Other lines and lines that begin with # are left alone. A key can be
    /// written in capitals. The last line of a key counts.
    pub fn parse(text: &str) -> Setup {
        let mut s = Setup::default();
        for line in text.trim_start_matches('\u{feff}').lines() {
            let Some((key, value)) = line.split_once(':') else { continue };
            let value = value.trim().to_string();
            match key.trim().to_lowercase().as_str() {
                "equipment" => s.equipment = value,
                "operator" => s.operator = value,
                "unit" | "serial" => s.unit = value,
                _ => {}
            }
        }
        s
    }

    /// The three lines, as they are kept in the file.
    pub fn text(&self) -> String {
        format!("Equipment: {}\nOperator: {}\nUnit: {}\n", self.equipment.trim(), self.operator.trim(), self.unit.trim())
    }

    /// `old` with these three in it: the last line of a key is changed, a key that has none is added at the end, and
    /// every other line stays as it is.
    fn put_into(&self, old: &str) -> String {
        let eol = if old.contains("\r\n") { "\r\n" } else { "\n" };
        let mut lines: Vec<String> = old.split_inclusive('\n').map(String::from).collect();
        let mut added = String::new();
        for (key, also, value) in [("Equipment", "equipment", &self.equipment), ("Operator", "operator", &self.operator), ("Unit", "serial", &self.unit)] {
            let is = |name: &str| {
                let name = name.trim_start_matches('\u{feff}').trim().to_lowercase();
                name == key.to_lowercase() || name == also
            };
            match lines.iter_mut().rev().find(|l| l.split_once(':').is_some_and(|(k, _)| is(k))) {
                Some(line) => {
                    let Some((name, was)) = line.split_once(':') else { continue };
                    if was.trim() != value.trim() {
                        let end = &was[was.trim_end_matches(['\r', '\n']).len()..];
                        *line = format!("{name}: {}{end}", value.trim());
                    }
                }
                None if !value.trim().is_empty() => added += &format!("{key}: {}{eol}", value.trim()),
                None => {}
            }
        }
        let mut text = lines.concat();
        if !added.is_empty() && !text.is_empty() && !text.ends_with('\n') {
            text += eol;
        }
        text + &added
    }

    /// These three as they stand in the boxes of the window, once the file says `now` and no more `was`. A line that changed goes
    /// into its box. A box that a person typed in or emptied stays: it does not hold what the window put there, `filled`.
    pub fn follow(&self, filled: &Setup, was: &Setup, now: &Setup) -> Setup {
        let one = |of: fn(&Setup) -> &String| {
            let (mine, put, new) = (of(self), of(filled), of(now));
            (if new.trim() != of(was).trim() && mine.trim() == put.trim() { new } else { mine }).clone()
        };
        Setup { equipment: one(|s| &s.equipment), operator: one(|s| &s.operator), unit: one(|s| &s.unit) }
    }

    pub fn is_empty(&self) -> bool {
        [&self.equipment, &self.operator, &self.unit].iter().all(|v| v.trim().is_empty())
    }

    /// What goes on the report, in its order: only what was filled.
    pub fn lines(&self) -> Vec<(String, String)> {
        [("Equipment", &self.equipment), ("Operator", &self.operator), ("Unit", &self.unit)].into_iter().filter(|(_, v)| !v.trim().is_empty()).map(|(k, v)| (k.to_string(), v.trim().to_string())).collect()
    }
}

/// The three lines beside the captures, empty when there is no file. A file that is there and cannot be read is no empty one.
pub fn read_setup(folder: &Path) -> Result<Setup, String> {
    match quarter_report::read_file(folder.join(SETUP), crate::csv::LARGEST_CAPTURE) {
        Ok(b) => String::from_utf8(b).map(|t| Setup::parse(&t)).map_err(|_| format!("{SETUP} is not a UTF-8 file, so the equipment and operator were not read. Save it as UTF-8 in your editor and open the folder again")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Setup::default()),
        Err(e) => Err(format!("Could not open {SETUP}: {e}")),
    }
}

/// Keeps the three lines beside the captures. Nothing is written when they say what the file says, or when they are empty
/// and there is no file. Whether it was written.
pub fn save_setup(folder: &Path, setup: &Setup) -> Result<bool, String> {
    let file = folder.join(SETUP);
    let was = read_setup(folder)?;
    let exists = file.is_file();
    if (!exists && setup.is_empty()) || (exists && Setup::parse(&setup.text()) == was) {
        return Ok(false);
    }
    let text = match quarter_report::read_text(&file, crate::csv::LARGEST_CAPTURE) {
        Ok(old) if exists => setup.put_into(&old),
        _ => setup.text(),
    };
    quarter_link::whole(&file, text).map_err(|e| format!("Could not write {SETUP}: {e}"))?;
    Ok(true)
}

/// The same for the boxes of the window, and never over what an editor wrote since the file was read: `was` is what it said then.
/// When it says something else now, nothing is written, and what it says comes back. A file that is gone is written again.
pub fn keep_setup(folder: &Path, boxes: &Setup, was: &Setup) -> Result<Option<Setup>, String> {
    let now = read_setup(folder)?;
    if now != *was && now != Setup::parse(&boxes.text()) && folder.join(SETUP).exists() {
        return Ok(Some(now));
    }
    save_setup(folder, boxes).map(|_| None)
}

/// The company in the text of `setup.txt`: its last line `Company: ...`.
fn company_in(text: &str) -> Option<String> {
    text.trim_start_matches('\u{feff}').lines().rev().find_map(|l| l.split_once(':').filter(|(k, _)| k.trim().eq_ignore_ascii_case("company")).map(|(_, v)| v.trim().to_string()))
}

/// The company name for the report that is kept beside the captures. Empty when there is none, or when the file cannot be read.
pub fn read_company(folder: &Path) -> String {
    quarter_report::read_text(folder.join(SETUP), csv::LARGEST_CAPTURE).ok().and_then(|t| company_in(&t)).unwrap_or_default()
}

/// The three lines and the company, or why the file that is there cannot be read.
pub fn read_lines(folder: &Path) -> Result<(Setup, String), String> {
    let setup = read_setup(folder)?;
    match quarter_report::read_text(folder.join(SETUP), csv::LARGEST_CAPTURE) {
        Ok(t) => Ok((setup, company_in(&t).unwrap_or_default())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok((setup, String::new())),
        Err(e) => Err(format!("Could not open {SETUP}: {e}")),
    }
}

/// [`keep_setup`] where the company was changed by another program counts too: then nothing is written, and all four lines come back.
/// The company itself is written by [`keep_company`].
pub fn keep_lines(folder: &Path, boxes: &(Setup, String), was: &(Setup, String)) -> Result<Option<(Setup, String)>, String> {
    let now = read_lines(folder)?;
    if now.1 != was.1.trim() && now.1 != boxes.1.trim() && folder.join(SETUP).exists() {
        return Ok(Some(now));
    }
    Ok(keep_setup(folder, &boxes.0, &was.0)?.map(|new| (new, now.1)))
}

/// Keeps the company name in `setup.txt`, as a line of its own, and leaves every other line. `was` is what the file said when it was
/// read: a name that another program wrote since is not written over. One that is gone is written again.
pub fn keep_company(folder: &Path, name: &str, was: &str) -> Result<(), String> {
    let (file, name) = (folder.join(SETUP), name.trim());
    let old = match quarter_report::read_text(&file, csv::LARGEST_CAPTURE) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(format!("The company name was not kept. Could not open {SETUP}: {e}")),
    };
    let now = company_in(&old).unwrap_or_default();
    if now == name {
        return Ok(());
    }
    if !now.is_empty() && now != was.trim() {
        return Err(format!("The company name was not kept: {SETUP} was changed by another program and says {now:?} now. Open the folder again"));
    }
    let eol = if old.contains("\r\n") { "\r\n" } else { "\n" };
    let mut text: String = old.split_inclusive('\n').filter(|l| company_in(l).is_none()).collect();
    if !name.is_empty() {
        if !text.is_empty() && !text.ends_with('\n') {
            text += eol;
        }
        text += &format!("Company: {name}{eol}");
    }
    quarter_link::whole(&file, text).map_err(|e| format!("Could not write {SETUP}: {e}"))?;
    Ok(())
}

/// What can be measured on a channel and asked for in a limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum What {
    Highest,
    Lowest,
    PeakToPeak,
    Mean,
    Rms,
    HighLevel,
    LowLevel,
    Frequency,
    Period,
    Duty,
    Rise,
    Fall,
    PositiveWidth,
    NegativeWidth,
    Overshoot,
    Undershoot,
}

impl What {
    pub const ALL: [What; 16] = [What::Highest, What::Lowest, What::PeakToPeak, What::Mean, What::Rms, What::HighLevel, What::LowLevel, What::Frequency, What::Period, What::Duty, What::Rise, What::Fall, What::PositiveWidth, What::NegativeWidth, What::Overshoot, What::Undershoot];

    pub fn name(self) -> &'static str {
        match self {
            What::Highest => "Max",
            What::Lowest => "Min",
            What::PeakToPeak => "Peak to peak",
            What::Mean => "Mean",
            What::Rms => "RMS",
            What::HighLevel => "High level",
            What::LowLevel => "Low level",
            What::Frequency => "Frequency",
            What::Period => "Period",
            What::Duty => "Duty cycle",
            What::Rise => "Rise time",
            What::Fall => "Fall time",
            What::PositiveWidth => "Positive width",
            What::NegativeWidth => "Negative width",
            What::Overshoot => "Overshoot",
            What::Undershoot => "Undershoot",
        }
    }

    /// The words that people type for it too: the ones of before, and those of the scopes.
    fn also(self) -> &'static [&'static str] {
        match self {
            What::Highest => &["highest", "maximum", "vmax"],
            What::Lowest => &["lowest", "minimum", "vmin"],
            What::PeakToPeak => &["pk-pk", "vpp"],
            What::Mean => &["average", "avg", "vavg"],
            What::Rms => &["vrms"],
            What::HighLevel => &["top", "vtop"],
            What::LowLevel => &["base", "vbase"],
            What::Frequency => &["freq"],
            What::Period => &[],
            What::Duty => &["duty"],
            What::Rise => &["rise", "rise time worst", "rise worst", "rise time worst cycle"],
            What::Fall => &["fall", "fall time worst", "fall worst", "fall time worst cycle"],
            What::PositiveWidth => &["pos width", "+width", "pulse width", "positive width worst", "positive width worst cycle"],
            What::NegativeWidth => &["neg width", "-width", "negative width worst", "negative width worst cycle"],
            What::Overshoot => &["positive overshoot", "overshoot worst", "overshoot worst cycle"],
            What::Undershoot => &["negative overshoot", "undershoot worst", "undershoot worst cycle"],
        }
    }

    /// The measurement of a table that these words name, as they are typed in a limit. The worst of all pulses is no value of a table.
    pub fn of(words: &str) -> Option<What> {
        What::ALL.into_iter().find(|w| w.name().eq_ignore_ascii_case(words) || w.also().iter().any(|n| !n.contains("worst") && n.eq_ignore_ascii_case(words)))
    }

    /// Its name in the JSON, which does not change when the words on the page do.
    pub fn key(self) -> &'static str {
        match self {
            What::Highest => "highest",
            What::Lowest => "lowest",
            What::PeakToPeak => "peak_to_peak",
            What::Mean => "mean",
            What::Rms => "rms",
            What::HighLevel => "high_level",
            What::LowLevel => "low_level",
            What::Frequency => "frequency",
            What::Period => "period",
            What::Duty => "duty",
            What::Rise => "rise",
            What::Fall => "fall",
            What::PositiveWidth => "positive_width",
            What::NegativeWidth => "negative_width",
            What::Overshoot => "overshoot",
            What::Undershoot => "undershoot",
        }
    }

    /// The unit of the answer, for a channel of this unit.
    pub fn unit(self, channel: &str) -> &str {
        match self {
            What::Frequency => "Hz",
            What::Period | What::Rise | What::Fall | What::PositiveWidth | What::NegativeWidth => "s",
            What::Duty | What::Overshoot | What::Undershoot => "%",
            _ => channel,
        }
    }

    fn of_time(self) -> bool {
        matches!(self, What::Frequency | What::Period | What::Rise | What::Fall | What::PositiveWidth | What::NegativeWidth)
    }

    /// Whether a curve has it once for each pulse or edge, so that a limit holds every one of them. A rise and a fall too, and
    /// they have an upper bound where too few samples lie on the edge: see `judge_edges`.
    pub(crate) fn of_each(self) -> bool {
        matches!(self, What::PositiveWidth | What::NegativeWidth | What::Overshoot | What::Undershoot)
    }

    pub fn value(self, m: &Measured) -> Option<f64> {
        match self {
            What::Highest => Some(m.max),
            What::Lowest => Some(m.min),
            What::PeakToPeak => Some(m.peak_to_peak),
            What::Mean => Some(m.mean),
            What::Rms => Some(m.rms),
            What::HighLevel => m.settled.1,
            What::LowLevel => m.settled.0,
            What::Frequency => m.frequency,
            What::Period => m.frequency.map(|f| 1. / f),
            What::Duty => m.duty.map(|d| d * 100.),
            // They have several, see `Row::rises` and `Row::cycles`.
            What::Rise | What::Fall | What::PositiveWidth | What::NegativeWidth | What::Overshoot | What::Undershoot => None,
        }
    }
}

/// What a rise is shorter than, when there are too few samples on the edge to say how long it is.
pub fn rise_under(m: &Measured) -> Option<f64> {
    m.edge.filter(|e| e.0 < 2).map(|e| e.1)
}

/// The measurements that a limit can ask for.
pub fn known() -> Vec<Known> {
    What::ALL.iter().map(|w| Known { name: w.name(), also: w.also(), unit: Some(w.unit("")).filter(|u| !u.is_empty()) }).chain(cycles::known()).collect()
}

/// A unit that a person gave a channel, because its file names none.
#[derive(Debug, Clone, PartialEq)]
pub struct Given {
    pub file: Option<String>,
    pub of: String,
    pub unit: &'static str,
}

/// What stands in `limits.txt`: the limits, and what the captures do not say themselves.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Ask {
    pub limits: Limits,
    /// Of the scope with its probe, as a part of the largest value of a channel. "accuracy 3 %" is 0.03.
    pub accuracy: f64,
    /// The second part of it, in volts or amperes: "accuracy 1.5 % + 10 mV" is (0.01, "V").
    pub offset: Option<(f64, &'static str)>,
    /// "rule simple" or "rule strict", which is the default.
    pub rule: Rule,
    /// "bandwidth 20 MHz": a one-pole low-pass in front of RMS and peak to peak, in hertz. 0 is none.
    pub bandwidth: f64,
    pub units: Vec<Given>,
    /// The lines `CH2 after CH1 1..5 ms`: each belongs to a limit of `limits`, which holds its words and its numbers.
    pub rails: Vec<Rail>,
    /// Limits that hold in a part of the time only.
    pub gates: Vec<Gate>,
    /// Limits of the time between two edges.
    pub edges: Vec<EdgeTime>,
    /// Limits of the phase of one channel against another.
    pub phases: Vec<Phase>,
    /// Limits that hold a channel against a mask file.
    pub mask_tests: Vec<MaskTest>,
    /// Current probes on a voltage input.
    pub probes: Vec<Probe>,
}

/// What a line of rail order adds to its limit: the channel it is counted from, and at what part of the settled level a
/// rail counts as up.
#[derive(Debug, Clone, PartialEq)]
pub struct Rail {
    /// Index in `Limits::all`.
    pub limit: usize,
    /// The channel that comes first.
    pub after: String,
    /// For a load step line it is the band of recovery in percent (1 unless the line says `within 2 %`). Else 90 unless the line says `at 50 %`. For a reset line it is the level of the reset (50 unless the line says `at 70 %`).
    pub percent: f64,
    /// Order of rails, or one of the lines of clocks and resets.
    pub kind: Kind,
}

mod clock_reset;
pub mod cycles;
pub mod edge_time;
pub mod gate;
mod load_step;
pub mod mask_test;
pub mod math;
pub mod phase;
pub mod probe;
pub mod rule;
pub mod typing;
pub use clock_reset::{Kind, STABLE_CYCLES};
pub use cycles::Cycles;
pub use edge_time::EdgeTime;
pub use gate::Gate;
pub use mask_test::MaskTest;
pub use phase::Phase;
pub use probe::Probe;
pub use rule::Rule;
pub(crate) use rule::By;

/// The measurement name of a rail line in the table and the page.
pub const RAIL: &str = "Rail delay";

/// Limits as they are written in a file, with more kinds of lines, such as "accuracy 3 %" and "lecroy*.csv: Ampl unit V". One
/// line that cannot be read refuses them all. A text without any limit is no mistake.
pub fn limits(text: &str) -> Result<Ask, String> {
    let (mut ask, mut rest, mut bad, mut rails, mut gates, mut edges, mut phases, mut masks) = (Ask::default(), String::new(), vec![], vec![], vec![], vec![], vec![], vec![]);
    for (i, line) in text.trim_start_matches('\u{feff}').lines().enumerate() {
        let t = line.trim();
        let mut wrong = |why: &str| bad.push(format!("line {}, \"{t}\": {why}", i + 1));
        let small = t.to_lowercase();
        if let Some(e) = edge_time::line(t) {
            match e {
                Ok(e) => edges.push(e),
                Err(e) => wrong(&e),
            }
        } else if let Some(p) = phase::line(t) {
            match p {
                Ok(p) => phases.push(p),
                Err(e) => wrong(&e),
            }
        } else if let Some(m) = mask_test::line(t) {
            match m {
                Ok(m) => masks.push(m),
                Err(e) => wrong(&e),
            }
        } else if let Some(kind) = Some(t).filter(|t| !t.starts_with('#')).and_then(clock_reset::kind_of).filter(|k| *k != Kind::Overshoot || !of_an_edge(t)) {
            match clock_reset::line(t, kind) {
                Ok(r) => rails.push(r),
                Err(e) => wrong(&e),
            }
        } else if !t.starts_with('#') && (small.contains(" after ") || small.contains(" before ")) {
            match rail(t) {
                Ok((l, a, p)) => rails.push((l, a, p, Kind::Order)),
                Err(e) => wrong(&e),
            }
        } else if let Some(p) = probe::line(t) {
            match p {
                Ok(p) => ask.probes.push(p),
                Err(e) => wrong(&e),
            }
        } else if let Some(g) = gate::line(t) {
            match g {
                Ok(g) => gates.push(g),
                Err(e) => wrong(&e),
            }
        } else if let Some(a) = small.strip_prefix("accuracy ") {
            // The number stands in small letters, the unit of the second part as it was typed.
            let offset = t.split_once('+').map(|(_, o)| amount_of(o));
            let percent = a.split_once('+').map_or(a, |x| x.0);
            match (percent.trim().strip_suffix('%').and_then(|v| v.trim().parse::<f64>().ok()).filter(|v| (0. ..=50.).contains(v)), offset) {
                (None, _) => wrong("write the accuracy in percent, such as: accuracy 3 %"),
                (_, Some(None)) => wrong("write the second part of the accuracy in volts or amperes, such as: accuracy 1.5 % + 10 mV"),
                // Without the part in percent the doubt of a difference, such as a peak to peak, would be nothing.
                (Some(v), Some(_)) if v == 0. => wrong("the part in percent has to be above zero, such as: accuracy 1.5 % + 10 mV"),
                (Some(v), o) => (ask.accuracy, ask.offset) = (v / 100., o.flatten()),
            }
        } else if let Some(word) = rule_of(&small) {
            match word {
                "simple" => ask.rule = Rule::Simple,
                "strict" | "guarded" => ask.rule = Rule::Strict,
                _ => wrong("the decision rule is rule strict or rule simple"),
            }
        } else if small.starts_with("bandwidth ") && !t.starts_with('#') {
            // The case of the unit is kept: MHz is mega and mHz is milli.
            match bandwidth_of(&t["bandwidth ".len()..]) {
                Some(v) => ask.bandwidth = v,
                None => wrong("write the bandwidth as a frequency above zero, such as: bandwidth 20 MHz"),
            }
        } else if let Some((of, u)) = t.rsplit_once(" unit ").filter(|_| !t.starts_with('#') && !t.contains(['<', '>', '≤', '≥'])) {
            let (file, of) = of.split_once(':').map_or((None, of), |(f, o)| (Some(f.trim().to_string()), o));
            match scope::unit(u) {
                given if is_time(of) && given != Some((1., "s")) => wrong(TIME_UNIT),
                Some((1., unit)) if !of.trim().is_empty() => ask.units.push(Given { file, of: of.trim().into(), unit }),
                Some((_, plain)) => wrong(&format!("the values in the file are not scaled, so only a base unit can be used here, such as {plain}")),
                None => wrong(&format!("the unit \"{}\" is not known", u.trim())),
            }
        } else if let Some(why) = other_sign(t).or_else(|| channel_before_colon(t)) {
            wrong(&why);
        } else {
            rest += line;
        }
        // An empty line keeps the numbers of those after it.
        rest.push('\n');
    }
    if !Limits::none_in(&rest) {
        match Limits::read(&rest, &known(), scope::unit) {
            Ok(l) => ask.limits = l,
            Err(e) => bad.push(cycles::shorter(&e, cycles::MORE)),
        }
    } else if !rails.is_empty() || !gates.is_empty() || !edges.is_empty() || !phases.is_empty() || !masks.is_empty() {
        ask.limits.title = rest.lines().find_map(|l| l.trim().strip_prefix('#')).map(|h| h.trim().to_string()).unwrap_or_default();
    }
    // They stand after the other limits, in the order they were written.
    for (limit, from, to) in gates {
        ask.gates.push(Gate { limit: ask.limits.all.len(), from, to });
        ask.limits.all.push(limit);
    }
    for (limit, from, to) in edges {
        ask.edges.push(EdgeTime { limit: ask.limits.all.len(), from, to });
        ask.limits.all.push(limit);
    }
    for (limit, from, stat) in phases {
        ask.phases.push(Phase { limit: ask.limits.all.len(), from, stat });
        ask.limits.all.push(limit);
    }
    for (limit, mask, least) in masks {
        ask.mask_tests.push(MaskTest { limit: ask.limits.all.len(), mask, least });
        ask.limits.all.push(limit);
    }
    for (limit, after, percent, kind) in rails {
        ask.rails.push(Rail { limit: ask.limits.all.len(), after, percent, kind });
        ask.limits.all.push(limit);
    }
    // `CH1 min >= 3 V, CH1 max <= 3.6 V`: the first limit was read as a part of the channel name, and neither was checked.
    for l in ask.limits.all.iter().filter(|l| ["<=", ">=", "≤", "≥"].iter().any(|s| l.of.contains(*s))) {
        let n = text.trim_start_matches('\u{feff}').lines().position(|x| x.trim() == l.text.trim()).map_or(0, |i| i + 1);
        bad.push(format!("line {n}, \"{}\": write one limit on each line", l.text));
    }
    if bad.is_empty() { Ok(ask) } else { Err(bad.join("\n")) }
}

/// `CH1: max <= 3.6 V`: what stands before a colon is a file, so no channel is left. None when that is not the mistake.
fn channel_before_colon(line: &str) -> Option<String> {
    let reads = |t: &str| Limits::read(t, &known(), scope::unit).is_ok();
    let (name, rest) = line.split_once(':')?;
    // A name with an ending such as .csv is a file, and then it is the channel that is missing.
    let file = name.contains('*') || name.trim().rsplit_once('.').is_some_and(|x| x.1.len() == 3 && x.1.chars().all(|c| c.is_ascii_alphabetic()));
    if line.starts_with('#') || name.trim().is_empty() || file || reads(line) {
        return None;
    }
    let with = format!("{} {}", name.trim(), rest.trim());
    reads(&with).then(|| format!("what stands before a colon is a file name. For the channel {} leave the colon out: {with}", name.trim()))
}

/// What to write in place of a sign that no limit has: `<`, `>` and `±`. The line is refused all the same. None for a line that
/// can be read, and for one with a different mistake.
fn other_sign(line: &str) -> Option<String> {
    let reads = |t: &str| Limits::read(t, &known(), scope::unit).is_ok();
    // Only behind a measurement. In front of it the sign belongs to the name of a channel, such as D+-D-.
    let tolerance = ["±", "+/-", "+-"].iter().filter_map(|s| line.rsplit_once(*s)).any(|(before, _)| {
        let before = before.to_lowercase();
        known().iter().any(|k| std::iter::once(&k.name).chain(k.also).any(|n| before.contains(&format!(" {} ", n.to_lowercase()))))
    });
    if line.starts_with('#') || !tolerance && !line.contains(['<', '>']) || reads(line) {
        return None;
    }
    if tolerance {
        return Some("a limit cannot be written as a value and its tolerance. Write the lowest and the highest value: 3.3 V ± 5 % is 3.135..3.465 V".into());
    }
    let with = if line.contains('<') { line.replacen('<', "<=", 1) } else { line.replacen('>', ">=", 1) };
    reads(&with).then(|| format!("limits are written with <= or >=. If you mean that, write {with}"))
}

/// Whether a line on a unit means the time column, and no channel.
fn is_time(of: &str) -> bool {
    of.trim().eq_ignore_ascii_case("time")
}

const TIME_UNIT: &str = "the times in the file are not scaled, so the only line for them is: Time unit s. If they are not in seconds, write their unit in the heading of the time column in the file, such as Time (ms)";

/// The note of a file whose time has no unit, when the limits give it: see [`Bench::hold`].
const SECONDS_GIVEN: &str = "The file gives no time unit. The unit s was set in the limits.";

/// `CH1 overshoot <= 10 %` is of every edge of a signal, in percent of the way between its levels, and `3V3 overshoot <= 80 mV`
/// is of a rail after its load step.
fn of_an_edge(line: &str) -> bool {
    line.contains('%') && !line.to_lowercase().contains(" within ")
}

/// "20 MHz", "500 kHz", "1000": a frequency in hertz, above zero. A bare number is hertz.
fn bandwidth_of(text: &str) -> Option<f64> {
    let t = text.trim();
    let end = (1..=t.len()).rev().filter(|i| t.is_char_boundary(*i)).find(|i| t[..*i].trim().parse::<f64>().is_ok())?;
    let v = t[..end].trim().parse::<f64>().ok()?;
    let k = if t[end..].trim().is_empty() { 1. } else { match scope::unit(t[end..].trim())? { (k, "Hz") => k, _ => return None } };
    Some(v * k).filter(|v| v.is_finite() && *v > 0.)
}

/// The word of a line such as "rule simple": two words, and the first is rule.
fn rule_of(small: &str) -> Option<&str> {
    let mut words = small.split_whitespace();
    let (first, word, more) = (words.next()?, words.next()?, words.next());
    (first == "rule" && more.is_none()).then_some(word)
}

/// "10 mV", "0.1 A": an amount above zero in volts or amperes, with its plain unit.
fn amount_of(text: &str) -> Option<(f64, &'static str)> {
    let t = text.trim();
    let end = t.find(|c: char| c.is_whitespace() || c.is_alphabetic() || c == 'µ' || c == 'μ')?;
    let v = t[..end].parse::<f64>().ok().filter(|v| v.is_finite() && *v > 0.)?;
    scope::unit(&t[end..]).filter(|u| u.1 == "V" || u.1 == "A").map(|(k, u)| (v * k, u))
}

/// "3 %", "1.5 % + 10.0 mV": the accuracy as it is shown.
pub fn accuracy_words(accuracy: f64, offset: Option<(f64, &str)>) -> String {
    let percent = format!("{} %", (accuracy * 1e5).round() / 1e3);
    offset.map_or(percent.clone(), |(v, u)| format!("{percent} + {}", quarter_report::exact(v, u)))
}

/// A number and its unit of time, as seconds: "0.5 ms", "5 ms", "2 s".
fn seconds(s: &str) -> Result<f64, String> {
    let s = s.trim();
    let end = s.char_indices().find(|(i, c)| !(c.is_ascii_digit() || matches!(c, '.' | '-' | '+') || (matches!(c, 'e' | 'E') && s[i + 1..].starts_with(|n: char| n.is_ascii_digit() || matches!(n, '-' | '+'))))).map_or(s.len(), |(i, _)| i);
    let v: f64 = s[..end].parse().ok().filter(|v: &f64| v.is_finite()).ok_or_else(|| format!("\"{s}\" must start with a number"))?;
    let u = s[end..].trim();
    if u.is_empty() {
        return Err(format!("\"{s}\" has no unit of time, such as ms"));
    }
    match scope::unit(u) {
        Some((k, "s")) => Ok(v * k),
        _ => Err(format!("the unit \"{u}\" is not a unit of time")),
    }
}

/// One line of rail order, written as `CH2 after CH1 1..5 ms`, `CH3 after CH2 >= 0.5 ms`, `CH2 after CH1 <= 5 ms`, or in
/// order only: `CH1 before CH2` and `CH2 after CH1`. `at 50 %` at the end changes the 90 % at which a rail counts as up.
fn rail(written: &str) -> Result<(Limit, String, f64), String> {
    let (line, requirement) = quarter_report::limits::requirement_of(written)?;
    let (file, rest) = match line.split_once(':') {
        Some((f, r)) => (Some(f.trim().to_string()), r.trim()),
        None => (None, line.trim()),
    };
    let small = rest.to_lowercase();
    let (a, b) = (small.find(" after "), small.find(" before "));
    let (at, word) = match (a, b) {
        (Some(_), Some(_)) => return Err("write one of after and before in a line".into()),
        (Some(i), None) => (i, " after "),
        (None, Some(i)) => (i, " before "),
        (None, None) => return Err("write it as CH2 after CH1 1..5 ms".into()),
    };
    let (first, mut tail) = (rest[..at].trim(), rest[at + word.len()..].trim());
    // The level, last: "at 50 %".
    let mut percent = 90.;
    if let Some(i) = tail.to_lowercase().rfind(" at ") {
        percent = tail[i + 4..].trim().strip_suffix('%').and_then(|v| v.trim().parse::<f64>().ok()).filter(|v| (1. ..=99.).contains(v)).ok_or("write the level in percent from 1 to 99, such as: at 50 %")?;
        tail = tail[..i].trim();
    }
    let (other, spec) = if let Some(i) = tail.find(['>', '<', '≥', '≤']) {
        (tail[..i].trim(), Some(&tail[i..]))
    } else if let Some(i) = tail.find("..") {
        // The number in front of the two dots: "1..5 ms" or "1 ms..5 ms".
        let head = tail[..i].trim_end();
        let word = |s: &str| s.rfind(char::is_whitespace).map_or(0, |k| k + 1);
        let numeric = |s: &str| s.starts_with(|c: char| c.is_ascii_digit() || matches!(c, '-' | '+' | '.'));
        let mut start = word(head);
        if !numeric(&head[start..]) {
            start = word(head[..start].trim_end());
        }
        (head[..start].trim(), Some(&tail[start..]))
    } else {
        (tail, None)
    };
    if first.contains(['<', '>', '≤', '≥']) || first.contains("..") {
        return Err("after and before go between two channels. For a part of the time write both ends, such as: CH1 max <= 3 V from 20 us to 5 ms".into());
    }
    if first.is_empty() || other.is_empty() || first.contains('*') || other.contains('*') {
        return Err("name one channel on each side, such as CH2 after CH1 1..5 ms".into());
    }
    if first.eq_ignore_ascii_case(other) {
        return Err("a rail cannot come before or after itself".into());
    }
    let (of, after, least, most) = if word == " before " {
        if spec.is_some() {
            return Err("before has no time: write CH1 before CH2, or CH2 after CH1 1..5 ms".into());
        }
        (other, first, Some(0.), None)
    } else {
        let (least, most) = match spec {
            None => (Some(0.), None),
            Some(s) => {
                let s = s.trim();
                if let Some(v) = s.strip_prefix(">=").or_else(|| s.strip_prefix('≥')) {
                    (Some(seconds(v)?), None)
                } else if let Some(v) = s.strip_prefix("<=").or_else(|| s.strip_prefix('≤')) {
                    // At most is also "not before": a rail that came first is out of order, whatever its size.
                    (Some(0.), Some(seconds(v)?))
                } else if let Some((lo, hi)) = s.split_once("..") {
                    let high = seconds(hi)?;
                    let tail = &hi.trim()[hi.trim().find(|c: char| c.is_alphabetic() || c == 'µ' || c == 'μ').unwrap_or(hi.trim().len())..];
                    let low = seconds(lo).or_else(|e| lo.trim().parse::<f64>().map_err(|_| e).and_then(|_| seconds(&format!("{}{tail}", lo.trim()))))?;
                    if low > high {
                        return Err("the lower delay must come first".into());
                    }
                    (Some(low), Some(high))
                } else {
                    return Err("use >=, <= or a range such as 1..5 ms".into());
                }
            }
        };
        (first, other, least, most)
    };
    Ok((Limit { text: written.trim().into(), file, of: of.into(), what: RAIL, least, most, unit: "s".into(), requirement }, after.into(), percent))
}

/// The same text in a window, where it is half written most of the time. The lines that can be read are held, and the
/// others come back with their number and the reason. But a line that would change the results of the others, such as the
/// accuracy or a unit, leaves nothing to hold: without it a value too close to call would pass. A line that nobody can
/// place, as `acuracy 3 %`, counts as one of those. The page of captures knows the channels and uses [`typing::hold`].
pub fn limits_so_far(text: &str) -> Result<(Ask, Vec<(usize, String)>), String> {
    let (mut good, mut bad) = (String::new(), vec![]);
    for (i, line) in text.trim_start_matches('\u{feff}').lines().enumerate() {
        let t = line.trim();
        match if t.is_empty() || t.starts_with('#') { Ok(()) } else { limits(t).map(drop) } {
            Ok(()) => good += line,
            Err(_) if !(t.contains(['<', '>', '≤', '≥']) || t.contains("..") || t.contains(" after ") || t.contains(" before ")) => return limits(text).map(|a| (a, vec![])),
            Err(e) => bad.push((i + 1, e.split_once("\": ").map_or(e.clone(), |x| x.1.to_string()))),
        }
        good.push('\n');
    }
    limits(&good).map(|a| (a, bad))
}

/// `NRST release after 3V3` without a time is a limit of its own: any time after. It is also what is left of
/// `NRST release after 3V3 >= 1 ms` in a file that was cut off, and then it would pass too easily.
pub fn last_limit_open(text: &str) -> Result<(), String> {
    let last = text.lines().last().unwrap_or("").trim();
    if quarter_report::ends_its_line(text) || last.starts_with('#') || !last.contains(" after ") || last.contains(['<', '>', '≤', '≥']) || last.contains("..") {
        return Ok(());
    }
    Err(format!("the last line, \"{last}\", has no time and no line break, as in a file that was cut off. If the list is whole, add an empty line at its end"))
}

/// Why the limits beside the captures were not read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotRead {
    /// It could not be opened now, as when Excel or a sync program holds it. A later try can go well.
    NotOpened(String),
    /// It was opened, and it is no list of limits. It is that until somebody changes it.
    NotText(String),
}

impl NotRead {
    /// In words, without a full stop.
    pub fn words(self) -> String {
        match self { NotRead::NotOpened(why) | NotRead::NotText(why) => why }
    }
}

/// The limits that lie beside the captures, empty when there are none. A file that is there and cannot be read is no empty one.
pub fn read_limits(folder: &Path) -> Result<String, String> {
    read_list(folder).map_err(NotRead::words)
}

/// The same, which tells a file that could not be opened from one that cannot be read as limits.
pub fn read_list(folder: &Path) -> Result<String, NotRead> {
    match quarter_report::read_file(folder.join(LIMITS), crate::csv::LARGEST_CAPTURE) {
        Ok(b) => String::from_utf8(b).map_err(|_| NotRead::NotText(format!("{LIMITS} is not a UTF-8 file, so the limits were not read. Save it as UTF-8 in your editor and open the folder again. The file was not changed"))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        // Larger than any list. It stays so until it is changed.
        Err(e) if e.kind() == std::io::ErrorKind::InvalidData => Err(NotRead::NotText(format!("Could not open {LIMITS}: {e}"))),
        Err(e) => Err(NotRead::NotOpened(format!("Could not open {LIMITS}: {e}"))),
    }
}

/// Whether two lists say the same: the line endings do not count.
pub fn same_limits(a: &str, b: &str) -> bool {
    a.replace("\r\n", "\n") == b.replace("\r\n", "\n")
}

/// A list as Save writes it: its last line has its end. Without it the list reads as a file that was cut off.
fn ended(text: &str) -> String {
    if text.is_empty() || quarter_report::ends_its_line(text) { text.into() } else { format!("{text}\n") }
}

/// Whether Save would leave the file as it is: `saved` is what stands in it, and `text` what is typed.
pub fn is_saved(text: &str, saved: &str) -> bool {
    same_limits(text, saved) || same_limits(&ended(text), saved)
}

/// Writes the limits beside the captures. `was` is what stood there when they were opened: what somebody else wrote since
/// then is not lost, nor what cannot be read here.
pub fn save_limits(folder: &Path, was: &str, text: &str) -> Result<PathBuf, String> {
    let text = ended(text);
    // A file with CRLF lines keeps them: the editor holds LF only.
    let text = &if was.contains("\r\n") { text.replace("\r\n", "\n").replace('\n', "\r\n") } else { text.to_string() };
    if !same_limits(&read_limits(folder)?, was) {
        return Err(format!("{LIMITS} was changed by another program after it was opened here. Open the folder again to load the new version"));
    }
    let file = folder.join(LIMITS);
    // All of it or nothing: a full disk must not leave half a list.
    quarter_link::whole(&file, text).map_err(|e| e.to_string())?;
    Ok(file)
}

/// One channel of one file.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub file: usize,
    pub channel: String,
    /// "V", "A", or nothing when the file does not say and nobody gave it.
    pub unit: String,
    /// True when the unit was given in the limits, and is not from the file.
    pub given: bool,
    pub measured: Option<Measured>,
    /// All its complete rises. None in a curve that is only noise.
    pub rises: Vec<Edge>,
    /// Its cycles, its falls, and how far it goes past its levels.
    pub cycles: Cycles,
    /// Whether it reaches the lowest and the highest value that the converter can give: what lies beyond is lost.
    pub ends: (bool, bool),
    /// Whether it stays flat at its lowest and at its highest value while the file does not say where the range of the scope
    /// ends. A clean square wave does, and so does one that was cut off there: the file alone cannot tell the two apart.
    pub flat: (bool, bool),
    /// The step in which the file has its values, 0 when they are not in steps. From 8 bits over the screen.
    pub step: f64,
    /// Why nobody can tell the step: the curve has only one value, or two.
    pub unsure: &'static str,
    /// Why there is no measurement.
    pub why: String,
    pub samples: Vec<f64>,
    /// What RMS and peak to peak are when the limits name a bandwidth: measured on the capture through the low-pass, or why
    /// they cannot be. None when no bandwidth is named.
    pub band: Option<Result<measure::Noise, String>>,
    /// The largest value of the whole capture, when these are the samples of a part of it. The accuracy of a scope is a part of
    /// its range, and a quiet stretch beside a high peak was measured on the range of the peak. 0 otherwise.
    pub range: f64,
    /// Set when the limits name a current probe for it: the factor, or why it cannot be used.
    pub probe: Option<Result<probe::Probed, String>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct File {
    pub name: String,
    pub sha256: String,
    /// Why it was not read. The rest is empty then.
    pub refused: Option<String>,
    pub time: Vec<f64>,
    pub notes: Vec<String>,
    /// False when the file has no time for its samples.
    pub timed: bool,
    /// The file gives no unit for its time and seconds were a guess. A limit of time is not held against a guess.
    pub assumed: bool,
    /// Why the file is not whole.
    pub cut: Option<String>,
    /// The first stretch without samples, in words: what happened in it is not known, so nothing over this time can pass.
    pub missing: Option<String>,
    /// Named columns that are blank in every row, and digital channels of a scope file: no value, and nothing was checked of them.
    pub empty: Vec<String>,
    /// The reader it went through, when no real file has proven it: see [`crate::proof::unproven`].
    pub unproven: Option<(String, String)>,
}

impl File {
    /// Why nothing over the time of this file can pass: it was cut off, or samples are missing in it. What was seen beyond
    /// its limit has failed all the same.
    pub fn broken(&self) -> Option<&String> {
        self.cut.as_ref().or(self.missing.as_ref())
    }

    /// Why no time of this file is known, though it has times: its header names another sample interval than its time column has.
    pub fn time_differs(&self) -> Option<&str> {
        scope::time_differs(&self.notes)
    }

    /// Whether its times are the times of the signal: it has them, with a unit, and its header does not speak against them. Else a
    /// place in it is not named in words.
    pub fn time_known(&self) -> bool {
        self.timed && !self.assumed && self.time_differs().is_none()
    }

    /// Why a channel of [`File::empty`] was not checked.
    fn gone(&self, name: &str) -> String {
        self.notes.iter().find(|n| n.starts_with(&format!("{name} is left out: "))).map_or(format!("{name} is empty in this file, not checked."), |n| format!("{n} Not checked."))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Verdict {
    pub limit: usize,
    /// None when the limit fits no file.
    pub file: Option<usize>,
    /// None when the file does not have the channel.
    pub row: Option<usize>,
    pub value: Option<f64>,
    /// How the value is shown.
    pub found: String,
    pub answer: Answer,
    /// How far the value may be off, as it was held: closer to a limit than that, it is not called.
    pub doubt: Option<f64>,
    /// The value is only what was seen of a curve that goes on beyond the screen or the file: it can only be further out.
    pub seen: bool,
    /// Where the value was read, for a person who looks at the curve: none to two places in the time column of the file. Empty
    /// when it is of the whole curve, as a mean is, or was not measured. With `other`, the first place is on that signal and the
    /// second one on this, and of a time in which both are on it is where that begins and ends. Nothing is judged by it. A rail
    /// voltage of the power budget is a mean: its place is the sample furthest from the planned voltage.
    pub at: Vec<f64>,
    /// The row of the second signal: the one that a delay, a phase or a time between edges is counted from. For the power
    /// budget, whose answers have no `row`, the row of the capture that the value of the rail was read in.
    pub other: Option<usize>,
}

impl Verdict {
    /// Not checked, and nothing was measured.
    fn open(limit: usize, file: Option<usize>, row: Option<usize>, why: String) -> Verdict {
        Verdict { limit, file, row, value: None, found: String::new(), answer: Answer::NotChecked(why), doubt: None, seen: false, at: vec![], other: None }
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Bench {
    pub folder: String,
    pub limits: Limits,
    pub accuracy: f64,
    pub offset: Option<(f64, &'static str)>,
    pub rule: Rule,
    /// In hertz, 0 when none is named: see [`Ask::bandwidth`].
    pub bandwidth: f64,
    pub units: Vec<Given>,
    pub rails: Vec<Rail>,
    pub gates: Vec<Gate>,
    /// Limits of the time between two edges.
    pub edges: Vec<EdgeTime>,
    /// Limits of the phase of one channel against another.
    pub phases: Vec<Phase>,
    /// Limits that hold a channel against a mask file.
    pub mask_tests: Vec<MaskTest>,
    /// The mask files beside the captures: the name of each, and its text or why it cannot be read.
    pub masks: Vec<(String, Result<String, String>)>,
    /// Current probes on a voltage input.
    pub probes: Vec<Probe>,
    pub files: Vec<File>,
    pub rows: Vec<Row>,
    /// Which rows are channels of math, and how each is made.
    pub derived: Vec<(usize, math::Math)>,
    pub math_text: String,
    pub verdicts: Vec<Verdict>,
    /// What in the folder is no capture: notes, data sheets, folders without a table.
    pub others: Vec<String>,
    /// Lines of the limits that could not be read, while somebody writes them in a window. A command refuses them all.
    pub unread: Vec<usize>,
    /// One file was named and not its folder. Nothing else that may be a capture was looked at.
    pub alone: bool,
    /// There is no limits.txt beside the captures, and this name is nearly it. See [`Bench::list_not_read`].
    pub near: Option<String>,
    /// The equipment, the operator and the unit, from the file beside the captures.
    pub setup: Setup,
    /// What stands in `rails.txt` beside the captures (empty when there is none): the plan of the power budget.
    pub power_text: String,
    /// The lab table (`*.lab.csv`) beside the captures, with its name, when there is a `rails.txt`: meter rows for the budget.
    pub power_lab: Option<(String, crate::lab::Table)>,
    /// Where the answers of the power budget begin in `limits` and `verdicts`: they stand after the other limits.
    pub power_from: Option<usize>,
    /// The current of each rail of the plan, own and downstream.
    pub power_current: Vec<crate::power::CurrentRow>,
}

impl Bench {
    pub fn count(&self, f: impl Fn(&Answer) -> bool) -> usize {
        self.verdicts.iter().filter(|v| f(&v.answer)).count()
    }

    pub fn exit(&self) -> i32 {
        if self.crossed() > 0 { 3 } else if self.unheld() || self.not_all() { 5 } else { 0 }
    }

    /// Something is left that was not checked, so what passed is not all.
    pub fn not_all(&self) -> bool {
        self.open() + self.refused() + self.unread.len() + self.unnamed().len() > 0 || self.list_not_read().is_some()
    }

    /// A list of limits beside the captures that was not read, because its name is only nearly right. The power budget of a
    /// rails.txt can pass without it, and the person would think that the limits passed too. With limits from anywhere else, such
    /// as typed ones, it is nobody's list.
    pub fn list_not_read(&self) -> Option<&str> {
        self.near.as_deref().filter(|_| self.power_from.unwrap_or(self.limits.all.len()) == 0)
    }

    /// No limit was held against anything: there is no list, or one that was cut off or emptied. That never reads as passed.
    pub fn unheld(&self) -> bool {
        self.limits.all.is_empty() && self.verdicts.is_empty()
    }

    /// Files that are no table by their name and may be captures: a scope that saves `run1.txt` or `scope.csv.txt` would
    /// otherwise leave a folder that reads as all checked. A picture or a folder is not one.
    pub fn unnamed(&self) -> Vec<&str> {
        self.others.iter().map(String::as_str).filter(|n| looks_like_capture(n)).collect()
    }

    /// One file from one time to another, in seconds, measured again. The step of the converter and its ends are those of the
    /// whole capture. None when the file does not reach over the whole of that time.
    pub fn window(&self, file: usize, from: f64, to: f64) -> Option<Bench> {
        let f = &self.files[file];
        // The usual step, and not the mean one: a hole would make that longer.
        let dt = gaps::usual_step(&f.time).unwrap_or_else(|| every(f));
        let (first, last) = (*f.time.first()?, *f.time.last()?);
        if from < first - dt / 2. || to > last + dt / 2. {
            return None;
        }
        let (a, b) = (f.time.partition_point(|t| *t < from), f.time.partition_point(|t| *t <= to));
        let mut out = Bench { folder: self.folder.clone(), files: vec![File { time: f.time[a..b].to_vec(), missing: gaps::in_span(&f.time, from, to).map(|h| missing(h, f.timed)), ..f.clone() }], ..Bench::default() };
        for r in self.rows.iter().filter(|r| r.file == file) {
            let y = r.samples[a..b].to_vec();
            let lost = y.iter().filter(|v| !v.is_finite()).count();
            let measured = measure::capture(&out.files[0].time, &y);
            let (rises, cycles) = edges(&out.files[0].time, &y, measured.as_ref(), r.step, r.unsure);
            let why = if measured.is_some() { String::new() } else if lost > 0 { scope::torn(&f.notes).map_or_else(|| format!("{lost} samples in this time have no number: empty, or beyond the screen."), String::from) } else { "There are too few samples in this time.".into() };
            let range = r.samples.iter().filter(|v| v.is_finite()).fold(0f64, |m, v| m.max(v.abs()));
            let flat = flat_within(r, &y);
            out.rows.push(Row { file: 0, measured, rises, cycles, flat, why, samples: y, band: None, range, probe: None, ..r.clone() });
        }
        Some(out)
    }

    pub fn crossed(&self) -> usize {
        self.count(|a| *a == Answer::Crossed)
    }

    pub fn open(&self) -> usize {
        self.count(|a| matches!(a, Answer::NotChecked(_)))
    }

    pub fn refused(&self) -> usize {
        self.files.iter().filter(|f| f.refused.is_some()).count()
    }

    /// How many of the files are the same as another one, byte for byte.
    pub fn twins(&self) -> usize {
        self.files.iter().filter(|f| self.files.iter().any(|o| same_file(f, o))).count()
    }
}

fn same_file(a: &File, b: &File) -> bool {
    a.name != b.name && !a.sha256.is_empty() && a.sha256 == b.sha256
}

/// The different values of a capture, from the lowest. Two that differ only in their last digit are one: a Keysight writes
/// 613.06534148 and 613.06534149 mV for the same step of its converter.
fn levels(y: &[f64]) -> Vec<f64> {
    let mut v: Vec<f64> = y.iter().copied().filter(|v| v.is_finite()).collect();
    v.sort_by(f64::total_cmp);
    let near = v.last().zip(v.first()).map_or(0., |(b, a)| 1e-6 * (b - a));
    v.dedup_by(|b, a| *b - *a <= near);
    v
}

/// The step of the converter, and why nobody can tell it. The volts in a division say it, when the file has them: each
/// has 25 steps. Else it is the middle one of the gaps between the values, or of the changes from one sample to the next,
/// whichever is smaller: a clean edge has few values, and the gap between its levels is no step.
fn step(y: &[f64], levels: &[f64], division: Option<(f64, f64)>, repeats: bool) -> (f64, &'static str) {
    let middle = |mut v: Vec<f64>| { v.sort_by(f64::total_cmp); v.get(v.len() / 2).copied() };
    let gaps = || levels.windows(2).map(|w| w[1] - w[0]);
    if let Some(one) = division.map(|d| d.0 / 25.) {
        // A finer gap is another converter, or a mean of several curves.
        if levels.len() <= 1024 && gaps().fold(f64::INFINITY, f64::min) > 0.6 * one {
            return (one, "");
        }
    }
    let span = levels.last().zip(levels.first()).map_or(0., |(b, a)| b - a);
    let one = match levels.len() {
        0 | 1 => return (0., "The waveform has only one value, so the scope's resolution cannot be determined"),
        2 => span,
        // Thousands are numbers from a program, or a scope of 12 bits, whose steps are too small to matter.
        1025.. => return (0., ""),
        _ => {
            let least = 0.5 * gaps().fold(f64::INFINITY, f64::min);
            let changes = middle(y.windows(2).map(|w| (w[1] - w[0]).abs()).filter(|d| *d > least).collect()).unwrap_or(f64::INFINITY);
            middle(gaps().collect()).unwrap_or(0.).min(changes)
        }
    };
    if 8. * one <= span {
        return (one, "");
    }
    // Noise over a few steps is mostly between its ends. A signal is at them, and only passes the middle.
    let between = y.iter().filter(|v| (0.25..0.75).contains(&((*v - levels[0]) / span))).count();
    if between * 5 > y.len() {
        return (one, "");
    }
    // So few values are the last bit that flips now and then, or levels that the curve goes to. The rarer side says it, by
    // how long the curve stays there.
    let high = |v: &f64| *v - levels[0] > 0.5 * span;
    let rare = y.iter().filter(|v| high(v)).count() * 2 <= y.len();
    let runs: Vec<usize> = y.chunk_by(|a, b| high(a) == high(b)).filter(|r| high(&r[0]) == rare).map(<[f64]>::len).collect();
    let short = runs.iter().filter(|n| **n <= 2).count();
    match () {
        _ if repeats || short * 2 < runs.len().max(1) => (0., "The waveform has only a few values, so the scope's resolution cannot be determined"),
        _ if short >= 3 => (one, ""),
        _ => (0., ONE_STEP),
    }
}

pub(crate) const ONE_STEP: &str = "The waveform has only a few values. They may be ADC steps and not a signal";

/// Whether a curve reaches the lowest and the highest of the 256 values of an 8 bit converter. That is known when it goes
/// over all of them, or when the file says the volts in a division, of which each has 25 values around the offset. A flat
/// top alone is no sign: a clean square wave has one.
fn ends(levels: &[f64], division: Option<(f64, f64)>) -> (bool, bool) {
    let (Some(low), Some(high)) = (levels.first(), levels.last()) else { return (false, false) };
    let on = |v: f64| (v - v.round()).abs() < 0.1;
    let fits = |one: f64| one > 0. && levels.iter().all(|v| on((v - low) / one));
    let grid = levels.windows(2).map(|w| w[1] - w[0]).fold(f64::INFINITY, f64::min);
    // 256 values have 255 steps between them, and a curve over 256 steps has one value more than 8 bits.
    let exact = ((high - low) / grid - 255.).abs() < 0.1 && fits(grid);
    // Where the file rounds its values, the smallest gap is too small, and 255 of them are not the span. Then the span says the
    // step: with this many values between its ends, 255 steps fit and neither 254 nor 256 do. A few values fit by chance, and 85
    // steps of three times the size fit as well.
    let of = |steps: f64| (high - low) / steps;
    let near = (0.5..1.5).contains(&(grid / of(255.))) && fits(of(255.));
    let rounded = near && (levels.len() >= 32 && !fits(of(254.)) && !fits(of(256.)) || only_255(levels));
    if exact || rounded {
        return (true, true);
    }
    let Some((volts, offset)) = division else { return (false, false) };
    let code = |v: f64| (v + offset) / (volts / 25.);
    let (a, b) = (code(*low), code(*high));
    // Beyond 8 bits it is another converter, and its end is not known.
    if a < -128.1 || b > 128.1 {
        return (false, false);
    }
    (on(a) && a.round() <= -127., on(b) && b.round() >= 127.)
}

/// Whether the few values of a curve, as a square wave with a little noise has them, lie on 255 steps between their ends and on
/// no other number of steps near it. A value may be off a step by no more than the last digit in the file.
fn only_255(levels: &[f64]) -> bool {
    let (Some(low), Some(high)) = (levels.first(), levels.last()) else { return false };
    if levels.len() < 8 {
        return false;
    }
    let whole = |tens: f64| levels.iter().all(|v| (v * tens - (v * tens).round()).abs() < 1e-4 && (v * tens).abs() < 1e11);
    let digit = (0..=12).map(|d| 10f64.powi(d)).find(|t| whole(*t)).map_or(0., |t| 1. / t);
    let fits = |steps: u32| {
        let one = (high - low) / f64::from(steps);
        let room = (1.05 * digit / one + 1e-3).min(0.1);
        one > 0. && levels.iter().all(|v| { let at = (v - low) / one; (at - at.round()).abs() < room })
    };
    fits(255) && (171..510).all(|n| n == 255 || !fits(n))
}

/// Whether the volts in a division say where the range of an 8 bit converter ends, and the curve is in it.
fn range_known(levels: &[f64], division: Option<(f64, f64)>) -> bool {
    let (Some(low), Some(high), Some((volts, offset))) = (levels.first(), levels.last(), division) else { return false };
    let one = volts / 25.;
    // A finer gap is another converter, or a mean of several curves: see `step`.
    levels.len() <= 1024 && levels.windows(2).all(|w| w[1] - w[0] > 0.6 * one) && (low + offset) / one >= -128.1 && (high + offset) / one <= 128.1
}

/// Whether a curve stays flat at its lowest and at its highest value, as one that is cut off there does. A clean square wave
/// does too. The round top of a sine does not: it has at most 2.4 times as many samples on its highest level as on the next one.
/// Nor does a quiet rail whose last bit flips.
fn flat(y: &[f64], levels: &[f64], step: f64, unsure: &str) -> (bool, bool) {
    let (Some(low), Some(high)) = (levels.first(), levels.last()) else { return (false, false) };
    if levels.len() == 1 {
        return (true, true);
    }
    let span = high - low;
    if step > 0. && span < 8. * step || unsure == ONE_STEP && span < 0.05 * low.abs().max(high.abs()) {
        return (false, false);
    }
    let near = 1e-6 * span;
    let on = |level: f64| move |v: &&f64| (**v - level).abs() <= near;
    let stays = |level: f64, next: f64| {
        // The next level is of the same end of the curve only when it is not past the middle. Else nothing lies beside this one.
        let beside = if (next - level).abs() < 0.5 * span { y.iter().filter(on(next)).count() } else { 0 };
        let (mut run, mut longest) = (0usize, 0usize);
        for v in y {
            run = if on(level)(&v) { run + 1 } else { 0 };
            longest = longest.max(run);
        }
        longest >= 3 && y.iter().filter(on(level)).count() > 6 * beside
    };
    (stays(*low, levels[1]), stays(*high, levels[levels.len() - 2]))
}

/// The flat ends of a row that the curve is at in these of its samples: a flat top outside of them says nothing here.
fn flat_within(r: &Row, part: &[f64]) -> (bool, bool) {
    let span = |y: &[f64]| y.iter().filter(|v| v.is_finite()).fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| (a.min(*v), b.max(*v)));
    let (all, here) = (span(&r.samples), span(part));
    (r.flat.0 && here.0 <= all.0 + 0.5 * r.step, r.flat.1 && here.1 >= all.1 - 0.5 * r.step)
}

/// For a curve that is read outside a bench: the step of its converter, why nobody can tell it, and whether the curve
/// reaches the lowest and the highest value of the converter.
pub(crate) fn grain(y: &[f64], division: Option<(f64, f64)>, repeats: bool) -> (f64, &'static str, (bool, bool)) {
    let levels = levels(y);
    let (step, unsure) = step(y, &levels, division, repeats);
    (step, unsure, ends(&levels, division))
}

/// The two levels of a curve that has edges. Noise goes up and down too, and that is no edge: the levels have to lie many steps
/// of the file apart, and far more than one sample differs from the next, and the curve has to stay at a level or repeat.
fn swing(y: &[f64], m: &Measured, step: f64, unsure: &str) -> Option<(f64, f64)> {
    let (base, top) = (m.settled.0.unwrap_or(m.min), m.settled.1.unwrap_or(m.max));
    let mut apart: Vec<f64> = y.windows(2).map(|w| (w[1] - w[0]).abs()).collect();
    apart.sort_by(f64::total_cmp);
    let noise = apart.get(apart.len() / 2).copied().unwrap_or(0.);
    if unsure == ONE_STEP || m.settled == (None, None) && m.frequency.is_none() || top - base < 8. * step || top - base < 10. * noise {
        return None;
    }
    Some((base, top))
}

/// The rises of a curve that has any, and all that it has many times.
fn edges(x: &[f64], y: &[f64], m: Option<&Measured>, step: f64, unsure: &str) -> (Vec<Edge>, Cycles) {
    let Some((m, (base, top))) = m.and_then(|m| swing(y, m, step, unsure).map(|s| (m, s))) else { return (vec![], Cycles::default()) };
    (measure::rises(x, y, base, top), cycles::find(x, y, m, (base, top), step, !unsure.is_empty(), false))
}

/// What an accuracy in percent is taken of. A wrong gain makes a difference wrong by the same part, so of a signal that goes
/// from -5 V to 5 V it is the 10 V from peak to peak and not the 5 V of its highest.
fn accuracy_of(w: What, m: &Measured) -> f64 {
    let largest = m.max.abs().max(m.min.abs());
    if w == What::PeakToPeak { largest.max(m.max - m.min) } else { largest }
}

/// How far a measurement may be off, by what the file can tell.
fn doubt(w: What, m: &Measured, r: &Row, f: &File, by: &By) -> f64 {
    let dt = every(f);
    let hz = m.frequency.unwrap_or(0.);
    let late = dt / m.periods.max(1) as f64;
    match w {
        What::Frequency => hz * hz * late,
        What::Period => late,
        What::Duty => 100. * hz * dt,
        What::Rise | What::Fall => dt,
        // An offset is in both ends of a peak to peak alike, and falls out of it.
        What::PeakToPeak => 2. * r.step + by.accuracy * accuracy_of(w, m).max(r.range),
        _ => by.steps(w, r) * r.step + by.accuracy * accuracy_of(w, m).max(r.range) + by.amount(r),
    }
}

/// Whether nobody can tell how far a value in the unit of its channel is off: the file shows no step, and no accuracy was given.
fn guessed(w: What, r: &Row, by: &By) -> bool {
    w.unit("").is_empty() && !r.unsure.is_empty() && by.accuracy <= 0.
}

/// How far a measurement is taken to be off. Without a step and without an accuracy, 2 % of the largest value is asked as room.
/// That is more than one step of 8 bits, when a person has chosen the scale so that the curve fills a third of the screen.
fn off_by(w: What, m: &Measured, r: &Row, f: &File, by: &By) -> f64 {
    if guessed(w, r, by) { 0.02 * accuracy_of(w, m).max(r.range) } else { doubt(w, m, r, f, by) }
}

/// How far a mean may be from zero and still count as near zero, whatever its doubt. A mean that is 0 comes out a hair beside it.
/// Where the file shows no step and no accuracy was given, nothing says how far off it is: there it is 1 % of the largest sample.
pub(crate) fn near_zero(largest: f64, r: &Row, by: &By) -> f64 {
    let part = if r.step <= 0. && by.accuracy <= 0. && by.amount(r) <= 0. { 0.01 } else { 0. };
    (part + 1e-9) * largest
}

/// A hole in a capture, as a sentence. A file without a time counts its samples.
fn missing(h: gaps::Hole, timed: bool) -> String {
    format!("{}.", h.words(if timed { "s" } else { "" }))
}

/// Added to a hole in a file whose steps differ all along, as a simulator writes them.
const SIMULATED: &str = " The steps of this file are uneven. If a simulator wrote it, check its drawing in place of this file: voltage check DRAWING.asc.";

/// Whether more than a quarter of the steps are further than a tenth from the middle one. A scope that lost samples has few such.
fn uneven(time: &[f64]) -> bool {
    let mut steps: Vec<f64> = time.windows(2).map(|w| w[1] - w[0]).collect();
    steps.sort_by(f64::total_cmp);
    let Some(mid) = steps.get(steps.len() / 2).copied() else { return false };
    4 * steps.iter().filter(|s| (*s - mid).abs() > 0.1 * mid).count() > steps.len()
}

/// The time from one sample to the next.
fn every(f: &File) -> f64 {
    let n = f.time.len();
    if n > 1 { (f.time[n - 1] - f.time[0]) / (n - 1) as f64 } else { 0. }
}

/// Why a time cannot be taken from this file.
fn untimed(w: What, f: &File) -> Option<String> {
    if w.of_time() && !f.timed {
        return Some("The file gives no sample interval, or gives it in a unit that is not supported.".into());
    }
    if w.of_time() && f.assumed {
        return Some("The file gives no time unit, so a time in seconds is a guess and was not held against the limit. Name the unit in the time column, such as Time (s). If the times are in seconds, you can add a line to the limits instead: Time unit s".into());
    }
    f.time_differs().filter(|_| w.of_time()).map(String::from)
}

/// Why a limit in this unit says nothing of a channel without one.
fn no_unit(r: &Row, f: &File, unit: &str) -> String {
    match scope::unit_differs(&f.notes, &r.channel) {
        Some(why) => format!("{why} If the numbers in the file are in {unit}, add a line to the limits: {} unit {unit}", r.channel),
        None => format!("The file gives no unit for this channel. If you know it, add a line to the limits: {} unit {unit}", r.channel),
    }
}

/// Why nothing passes on what lies beyond the end of the converter.
pub(crate) const CLIPPED: &str = "The waveform reaches the ADC full scale, so it may be clipped. Anything beyond that is not in the file.";

/// Why a curve that reaches the end of the converter does not have this.
fn clipped(w: What, r: &Row) -> Option<String> {
    let (low, high) = r.ends;
    let lost = match w {
        What::Highest | What::HighLevel => high,
        What::Lowest | What::LowLevel => low,
        What::Frequency | What::Period => false,
        _ => low || high,
    };
    lost.then(|| CLIPPED.into())
}

/// What was measured, or why there is nothing. A rise and a fall are the slowest one here, when a sample or two lie on it, a
/// width is the mean of all, and an overshoot the furthest.
pub fn value(w: What, r: &Row, f: &File) -> Result<f64, String> {
    let Some(m) = &r.measured else { return Err(r.why.clone()) };
    if let Some(why) = untimed(w, f) {
        return Err(why);
    }
    // Noise is measured through the bandwidth limit when the limits name one: the other measurements stay on the raw samples.
    let through;
    let m = match (&r.band, w) {
        (Some(Err(why)), What::Rms | What::PeakToPeak) => return Err(why.clone()),
        (Some(Ok(n)), What::Rms | What::PeakToPeak) => {
            through = Measured { rms: n.rms, peak_to_peak: n.p2p, ..m.clone() };
            &through
        }
        _ => m,
    };
    if let Some(why) = clipped(w, r) {
        return Err(why);
    }
    if matches!(w, What::Frequency | What::Period | What::Duty) && (m.frequency.is_none() || r.unsure == ONE_STEP) {
        return Err("No steady frequency found. At least 1.5 clean periods are needed.".into());
    }
    if w.of_each() {
        return cycles::value(w, r, f);
    }
    if matches!(w, What::Rise | What::Fall) {
        let (edges, name) = if w == What::Rise { (&r.rises, "rise") } else { (&r.cycles.falls, "fall") };
        if r.unsure == ONE_STEP {
            return Err(format!("{ONE_STEP}, so there is no edge to measure."));
        }
        if edges.is_empty() {
            return Err("No complete edge found. An edge has to go from one level to the other and be well above the noise.".into());
        }
        return edges.iter().filter(|e| e.on >= 2).map(|e| e.time).max_by(f64::total_cmp).ok_or_else(|| format!("Too few samples on the edge. The {name} time is less than {}. Capture it with a faster sample rate.", quarter_report::text(edges.iter().map(|e| e.under).fold(0., f64::max), "s")));
    }
    w.value(m).ok_or_else(|| format!("There is no {} to measure in this curve.", w.name().to_lowercase()))
}

/// The same number with how far it may be off, to see whether two captures are different: by the steps and the samples of the
/// file alone. An accuracy that the limits give is left out, for the error of one scope is the same in all of its captures.
pub(crate) fn value_and_doubt(w: What, r: &Row, f: &File) -> Result<(f64, f64), String> {
    let v = value(w, r, f)?;
    let Some(m) = &r.measured else { return Err(r.why.clone()) };
    let apart = match (&r.band, w) { (Some(Ok(n)), What::Rms) => n.rms_doubt, (Some(Ok(n)), What::PeakToPeak) => n.p2p_doubt, _ => 0. };
    Ok((v, if w.of_each() { cycles::value_doubt(w, r, f) } else { apart + off_by(w, m, r, f, &By::default()) }))
}

/// Of which samples and periods a measurement is, when it is not of the whole capture, to stand behind its number: ", over 2
/// whole periods from -906 µs" of a mean, ", without the first 4 samples" of a frequency. A scope shows the mean of its whole
/// screen unless it is set to a cycle, so its number can be a different one. Empty for a measurement of all samples.
pub fn part_words(w: What, r: &Row, f: &File) -> String {
    let Some(m) = &r.measured else { return String::new() };
    let over = match (w, &r.band) {
        (What::Rms, Some(band)) => band.as_ref().ok().and_then(|n| n.over),
        (What::Mean | What::Rms, _) => m.over(),
        _ => None,
    };
    if let Some((n, from)) = over {
        return format!(", {}", measure::whole_periods(n, Some((from, "s")).filter(|_| f.time_known())));
    }
    match (w, m.left_out) {
        (What::HighLevel | What::LowLevel | What::Frequency | What::Period | What::Duty, Some(out)) => format!(", without the {}", out.words()),
        _ => String::new(),
    }
}

/// Samples at an end of a capture can be left out for its levels and its periods, and nobody can tell whether they were real: see
/// [`measure::LeftOut`]. So a mean, an RMS or a level passes only when it passes with them too, and nothing passes that is
/// counted on edges, for one of the edges may be theirs. The highest and the lowest are of all samples. How often the rest
/// repeats is what it is, and it repeats up to the ends of the capture.
fn with_left_out(l: &Limit, r: &Row, by: &By, said: Judged) -> Judged {
    let what = What::ALL.iter().copied().find(|w| w.name() == l.what);
    let out = match (what, &r.band) {
        (Some(What::Rms), Some(band)) => band.as_ref().ok().and_then(|n| n.left_out),
        _ => r.measured.and_then(|m| m.left_out),
    };
    let Some(out) = out.filter(|_| said.answer == Answer::Held) else { return said };
    let whole = match what {
        Some(What::Highest | What::Lowest | What::PeakToPeak | What::Frequency | What::Period | What::Duty) => return said,
        Some(What::Mean) => Some(out.mean),
        Some(What::Rms) => Some(out.rms),
        Some(What::HighLevel) => out.settled.1,
        Some(What::LowLevel) => out.settled.0,
        _ => None,
    };
    if whole.is_some_and(|v| by.hold(v, said.doubt.unwrap_or(0.), l.least, l.most, "") == Answer::Held) {
        return said;
    }
    let with = whole.map_or("No limit on edges, cycles or levels passes beside them.".to_string(), |v| {
        // The mean and the RMS with them are also of the parts of a period at both ends.
        let all = if matches!(what, Some(What::Mean | What::Rms)) { " over the whole capture" } else { "" };
        format!("With them the value{all} is {}.", shown(v, l))
    });
    let why = format!("{} {with} To check the rest, name its time in the limit or save the capture without {}.", out.unknown(&r.channel), if out.samples == 1 { "it" } else { "them" });
    Judged { answer: Answer::NotChecked(why), ..said }
}

/// Whether one or two samples are all that a curve of ten or more has above its middle (true) or below it (false). They may be
/// numbers that are wrong in the file, and then the levels and the edges are theirs and not those of the curve.
fn lone(r: &Row) -> Option<bool> {
    let m = r.measured.filter(|m| r.samples.len() >= 10 && m.max > m.min)?;
    let high = r.samples.iter().filter(|v| **v > m.min + (m.max - m.min) / 2.).count();
    if high <= 2 { Some(true) } else if r.samples.len() - high <= 2 { Some(false) } else { None }
}

/// Why nothing that is counted on levels or edges passes beside such samples.
fn lone_words(r: &Row) -> Option<String> {
    lone(r).map(|above| format!("Only one or two samples of {} lie {} the middle of its range. They may be wrong numbers, so its levels and its edges are not known. Look at them, or name a time without them in the limit.", r.channel, if above { "above" } else { "below" }))
}

/// Beside one or two samples that lie apart from all others, a level passes only when it passes without them too, and nothing
/// passes that is counted on edges. The highest and the lowest are of all samples, and a mean has them in it.
fn with_lone(l: &Limit, r: &Row, f: &File, by: &By, said: Judged) -> Judged {
    let Some(above) = lone(r).filter(|_| said.answer == Answer::Held) else { return said };
    let high = match What::ALL.iter().copied().find(|w| w.name() == l.what) {
        Some(What::Highest | What::Lowest | What::PeakToPeak | What::Mean | What::Rms | What::Frequency | What::Period | What::Duty) => return said,
        Some(What::HighLevel) => Some(true),
        Some(What::LowLevel) => Some(false),
        _ => None,
    };
    if let (Some(high), Some(m)) = (high, r.measured) {
        let middle = m.min + (m.max - m.min) / 2.;
        let (x, y): (Vec<f64>, Vec<f64>) = f.time.iter().zip(&r.samples).filter(|(_, v)| (**v > middle) != above).map(|(t, v)| (*t, *v)).unzip();
        // A rest that stays at no level is held at both of its ends.
        let levels = measure::capture(&x, &y).map(|m| {
            let level = if high { m.settled.1 } else { m.settled.0 };
            level.map_or([m.min, m.max], |v| [v, v])
        });
        if levels.is_some_and(|all| all.iter().all(|v| by.hold(*v, said.doubt.unwrap_or(0.), l.least, l.most, "") == Answer::Held)) {
            return said;
        }
    }
    Judged { answer: Answer::NotChecked(lone_words(r).unwrap_or_default()), ..said }
}

/// How a rise or a fall is shown, with its place among the others: "92.1 ns, slowest of 6".
pub fn rise_words(e: &Edge, all: &[Edge], limits: &[f64]) -> String {
    let size = |e: &Edge| if e.on >= 2 { e.time } else { e.under };
    let time = if e.on >= 2 { quarter_report::beside(e.time, limits, "s") } else { format!("< {}", quarter_report::text(e.under, "s")) };
    let place = match all.len() {
        0 | 1 => return time,
        _ if all.iter().all(|o| (size(o) - size(e)).abs() <= 1e-3 * size(e)) => return format!("{time}, all {} edges", all.len()),
        _ if all.iter().all(|o| size(o) <= size(e)) => "slowest",
        _ if all.iter().all(|o| size(o) >= size(e)) => "fastest",
        _ => "one",
    };
    format!("{time}, {place} of {} edges", all.len())
}

/// The slowest of these edges, as it is shown.
pub fn slowest(edges: &[Edge]) -> Option<String> {
    let resolved = edges.iter().filter(|e| e.on >= 2).max_by(|a, b| a.time.total_cmp(&b.time));
    let e = resolved.or_else(|| edges.iter().max_by(|a, b| a.under.total_cmp(&b.under)))?;
    Some(rise_words(e, edges, &[]))
}

/// What a limit found. The fields are those of [`Verdict`].
struct Judged {
    value: Option<f64>,
    found: String,
    answer: Answer,
    doubt: Option<f64>,
    seen: bool,
    at: Vec<f64>,
    other: Option<usize>,
}

impl Judged {
    /// Not checked, and nothing was measured.
    fn open(why: String) -> Judged {
        Judged { value: None, found: String::new(), answer: Answer::NotChecked(why), doubt: None, seen: false, at: vec![], other: None }
    }

    /// A value of the whole curve, held with this doubt.
    fn new(value: f64, found: String, answer: Answer, doubt: f64) -> Judged {
        Judged { value: Some(value), found, answer, doubt: Some(doubt), seen: false, at: vec![], other: None }
    }

    /// The same, read at these places.
    fn at(self, at: Vec<f64>) -> Judged {
        Judged { at, ..self }
    }

    /// The same, counted from the signal in this row.
    fn beside(self, other: usize) -> Judged {
        Judged { other: Some(other), ..self }
    }
}

/// The time of the highest or the lowest sample, or of both for a peak to peak, in their order. The first one when several are
/// equal. Empty for what is of the whole curve, and for a flat one: its samples are all the same.
fn places(what: What, x: &[f64], y: &[f64]) -> Vec<f64> {
    let furthest = |high: bool| {
        let mut best: Option<usize> = None;
        for (i, v) in y.iter().enumerate().filter(|(_, v)| v.is_finite()) {
            if best.is_none_or(|b| if high { *v > y[b] } else { *v < y[b] }) {
                best = Some(i);
            }
        }
        best
    };
    let (Some(low), Some(high)) = (furthest(false), furthest(true)) else { return vec![] };
    if y[low] == y[high] {
        return vec![];
    }
    let of = match what {
        What::Highest => vec![high],
        What::Lowest => vec![low],
        What::PeakToPeak => vec![low.min(high), low.max(high)],
        _ => vec![],
    };
    of.into_iter().filter_map(|i| x.get(i).copied()).collect()
}

/// Every edge is held against the limit, and the worst of them is the answer. `name` is rise or fall.
fn judge_edges(l: &Limit, edges: &[Edge], name: &str, dt: f64, rule: Rule) -> Judged {
    let one = |e: &Edge| {
        if e.on >= 2 {
            return rule.hold(e.time, dt, l.least, l.most, "The sample interval is too long for this limit.");
        }
        // Shorter than the limit in any case, or nobody knows. The last bits of a sum of times are no longer time.
        let within = |x: f64| e.under <= x * (1. + 1e-9);
        if l.least.is_some_and(within) {
            Answer::Crossed
        } else if l.least.is_none() && l.most.is_some_and(within) {
            Answer::Held
        } else {
            Answer::NotChecked(format!("Too few samples on the edge. The {name} time is less than {}. Capture it with a faster sample rate.", quarter_report::text(e.under, "s")))
        }
    };
    let rank = |a: &Answer| match a { Answer::Crossed => 0, Answer::NotChecked(_) => 1, Answer::Held => 2 };
    let size = |e: &Edge| if l.most.is_some() { -e.time } else { e.time };
    let worst = edges.iter().map(|e| (e, one(e))).min_by(|a, b| rank(&a.1).cmp(&rank(&b.1)).then(size(a.0).total_cmp(&size(b.0))));
    worst.map_or_else(|| Judged::open("There is no edge in this curve.".into()), |(e, a)| {
        let found = rise_words(e, edges, &l.least.into_iter().chain(l.most).collect::<Vec<_>>());
        Judged { value: Some(e.time).filter(|_| e.on >= 2), ..Judged::new(e.time, found, a, dt).at(vec![e.at, e.at + e.time]) }
    })
}

/// What was seen of a curve that goes on beyond the screen or the end of its file, when that alone is over the limit. What
/// was not seen can only make it worse.
fn seen(what: What, l: &Limit, r: &Row, f: &File, by: &By) -> Option<Judged> {
    if what.unit(&r.unit) != l.unit {
        return None;
    }
    let (low, high) = r.samples.iter().filter(|v| v.is_finite()).fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| (a.min(*v), b.max(*v)));
    // Of a part of a capture the range is that of the whole, as in `doubt`.
    let largest = low.abs().max(high.abs()).max(r.range);
    let doubt = 2. * r.step + if what == What::PeakToPeak { by.accuracy * largest.max(high - low) } else { by.accuracy * largest + by.amount(r) };
    let (v, word, over) = match what {
        What::Highest => (high, "at least", high - l.most?),
        What::PeakToPeak => (high - low, "at least", high - low - l.most?),
        What::Lowest => (low, "at most", l.least? - low),
        _ => return None,
    };
    (v.is_finite() && over > doubt && over > 0.).then(|| Judged { seen: true, ..Judged::new(v, format!("{word} {}", shown(v, l)), Answer::Crossed, doubt).at(places(what, &f.time, &r.samples)) })
}

/// A value with enough digits to differ from its limits.
fn shown(v: f64, l: &Limit) -> String {
    quarter_report::beside(v, &l.least.into_iter().chain(l.most).collect::<Vec<_>>(), &l.unit)
}

fn judge(l: &Limit, r: &Row, f: &File, by: &By) -> Judged {
    turned(l, r, f, by, with_lone(l, r, f, by, with_left_out(l, r, by, judge_kept(l, r, f, by))))
}

/// A current that reads below zero is under every max, and so is that of a board at twice its limit when the probe is the wrong
/// way round. So a limit with only an upper end does not pass on it when the same current with its sign turned is not inside
/// too. A mean near zero, as an alternating current has, says nothing of the probe, unless the current goes clearly below zero and
/// never above it, or half as far again below zero as above it: those are pulses the wrong way round. A limit on the mean itself is
/// held with the sign turned whenever the mean is below zero, near zero or not. With a lower end the limit says itself which way the current may flow.
fn turned(l: &Limit, r: &Row, f: &File, by: &By, said: Judged) -> Judged {
    let (Some(m), Some(most), None) = (&r.measured, l.most, l.least) else { return said };
    if said.answer != Answer::Held || r.unit != "A" || l.unit != "A" || most <= 0. {
        return said;
    }
    let doubt = |w| off_by(w, m, r, f, by).max(near_zero(accuracy_of(What::Mean, m), r, by));
    let (below, sample) = (m.mean < -doubt(What::Mean), doubt(What::Highest));
    let of_mean = l.what == What::Mean.name();
    let pulses = m.min < -sample && (m.max <= sample || m.mean <= doubt(What::Mean) && -m.min >= 1.5 * m.max);
    if !below && !of_mean && !pulses {
        return said;
    }
    // What is read with the sign turned: the max is then the lowest sample. Also with the samples that were left out at an end.
    let out = m.left_out;
    let read = match What::ALL.iter().copied().find(|w| w.name() == l.what) {
        Some(What::Highest) => [Some(m.min), None],
        Some(What::Lowest) => [Some(m.max), None],
        Some(What::Mean) => [Some(m.mean), out.map(|o| o.mean)],
        Some(What::HighLevel) => [m.settled.0.or(Some(m.min)), out.and_then(|o| o.settled.0)],
        Some(What::LowLevel) => [m.settled.1.or(Some(m.max)), out.and_then(|o| o.settled.1)],
        // The others have no sign, or are no current.
        _ => return said,
    };
    // Cut at the lower end of the converter, nobody knows how low it went.
    let cut = r.ends.0 && [What::Highest.name(), What::HighLevel.name()].contains(&l.what);
    let room = said.doubt.unwrap_or(0.);
    if !cut && read.into_iter().flatten().all(|v| by.hold(-v, room, None, Some(most), "") == Answer::Held) {
        return said;
    }
    // The mean of the periods can be above zero, and only that of the whole capture below it.
    let mean = out.filter(|_| m.mean >= 0.).map_or(m.mean, |o| o.mean);
    let how = if below || of_mean { format!("with a mean of {}", quarter_report::text(mean, "A")) } else if m.max <= sample { format!("down to {}, and never clearly above it", quarter_report::text(m.min, "A")) } else { format!("down to {}, and only up to {} above it", quarter_report::text(m.min, "A"), quarter_report::text(m.max, "A")) };
    let why = format!("The current reads below zero, {how}. The probe may be the wrong way round: turn it or invert the channel, and measure again. If this current may flow back, write a range, such as I(BAT) {} -1..0.45 A.", l.what.to_lowercase());
    Judged { answer: Answer::NotChecked(why), ..said }
}

fn judge_kept(l: &Limit, r: &Row, f: &File, by: &By) -> Judged {
    let no = Judged::open;
    let asked = cycles::asked(l.what);
    let Some(what) = asked.map(|a| a.0).or_else(|| What::ALL.iter().copied().find(|w| w.name() == l.what)) else { return no("Voltage does not measure this.".into()) };
    if f.broken().is_some() || r.measured.is_none() || r.ends != (false, false) {
        if let Some(crossed) = seen(what, l, r, f, by) {
            return crossed;
        }
    }
    if let Some(why) = f.broken() {
        return no(why.clone());
    }
    let Some(m) = &r.measured else { return no(r.why.clone()) };
    let unit = what.unit(&r.unit);
    if unit != l.unit && !what.of_time() {
        return no(if unit.is_empty() { no_unit(r, f, &l.unit) } else { format!("The channel is in {unit}, the limit in {}.", l.unit) });
    }
    if asked.is_some() || what.of_each() {
        return cycles::judge(l, what, asked.map_or(cycles::Stat::Worst, |a| a.1), r, f, by.rule);
    }
    let seen_whole = f.timed && !f.assumed && f.time_differs().is_none() && r.ends == (false, false);
    // The edges that are there can all be fast enough beside one that is not complete, or in a capture that shows too little.
    let all_edges = |edges: &[Edge], name: &str| {
        let mut said = judge_edges(l, edges, name, every(f), by.rule);
        let going = cycles::unsettled(&r.cycles, what == What::Rise);
        if said.answer == Answer::Held {
            let few = (r.samples.len() < gaps::FEW).then(|| format!("The capture has {} samples, too few to show what {} did between them. It takes {} or more.", r.samples.len(), r.channel, gaps::FEW));
            let slowest = edges.iter().map(|e| if e.on >= 2 { e.time } else { e.under }).fold(0., f64::max);
            let over = going.filter(|(most, _)| l.most.is_some_and(|x| most * slowest > x)).map(|g| g.1);
            if let Some(why) = few.or_else(|| cycles::unfinished(&r.cycles, edges, what == What::Rise, false)).or(over) {
                said.answer = Answer::NotChecked(why);
            }
        } else if said.answer == Answer::Crossed {
            // Too fast by what was seen, and an edge that goes on after the capture is slower than that.
            if let Some((_, why)) = going.filter(|(most, _)| l.least.is_some_and(|x| said.value.is_none_or(|v| v < x && most * v >= x))) {
                said.answer = Answer::NotChecked(why);
            }
        }
        said
    };
    match value(what, r, f) {
        _ if what == What::Rise && seen_whole && !r.rises.is_empty() => all_edges(&r.rises, "rise"),
        _ if what == What::Fall && seen_whole && !r.cycles.falls.is_empty() => all_edges(&r.cycles.falls, "fall"),
        Err(why) => no(why),
        Ok(v) => {
            let of_value = what.unit("").is_empty();
            let given = by.accuracy > 0.;
            let unsure = guessed(what, r, by);
            // The two ways of working a bandwidth limit out are apart by this much: a limit between them is too close to call.
            let apart = match (&r.band, what) { (Some(Ok(n)), What::Rms) => n.rms_doubt, (Some(Ok(n)), What::PeakToPeak) => n.p2p_doubt, _ => 0. };
            let room = apart + off_by(what, m, r, f, by);
            let set = || accuracy_words(by.accuracy, by.offset);
            let why = match (of_value, given) {
                (false, _) => "The sample interval is too long for this limit.".to_string(),
                _ if unsure => format!("{}. An uncertainty of 2 % of the value was assumed. To set your own, add a line such as: accuracy 3 %", r.unsure),
                _ if apart > 0. && !unsure => format!("The value is within the doubt of the limit. The two ways of working the bandwidth limit out are {} apart, and one ADC step is {}.", quarter_report::text(apart, &r.unit), quarter_report::text(r.step, &r.unit)),
                (true, false) => format!("The value is within two ADC steps of the limit. One step is {}.", quarter_report::text(r.step, &r.unit)),
                (true, true) if r.step == 0. => format!("The accuracy was given as {}.", set()),
                (true, true) => format!("One ADC step is {}, and the accuracy was set to {}.", quarter_report::text(r.step, &r.unit), set()),
            };
            let mut answer = if of_value { by.hold(v, room, l.least, l.most, &why) } else { by.rule.hold(v, room, l.least, l.most, &why) };
            // Two readings inside the limits show nothing of the time between them. One outside is outside all the same.
            let count = r.samples.iter().filter(|v| v.is_finite()).count();
            if answer == Answer::Held && count < gaps::FEW {
                answer = Answer::NotChecked(format!("The capture has {count} samples, too few to show what {} did between them. It takes {} or more.", r.channel, gaps::FEW));
            }
            // Through a bandwidth limit it is not the samples of the file that were measured.
            let at = if what == What::PeakToPeak && r.band.is_some() { vec![] } else { places(what, &f.time, &r.samples) };
            Judged::new(v, shown(v, l) + &part_words(what, r, f), answer, room).at(at)
        }
    }
}

/// When a rail came up: the time at which it has gone `percent` of the way from its low level to its settled level, once. For a
/// rail that starts at 0 V that is `percent` of its settled level; for one held at 1.0 V before it rises to 3.3 V, 90 % is 3.07 V.
/// Or why that cannot be said, which
/// is never a pass: a rail that is already up in the first sample, that never settles, that rises twice, or is clipped. The second
/// number is how much later it may have been, for a rail that still goes up a little where the capture ends.
fn came_up(r: &Row, f: &File, percent: f64) -> Result<(f64, f64), String> {
    came_up_as(r, f, percent, "up")
}

/// The same, with the word that a line that is already so in the first sample is told in: a rail is up, a reset is released.
fn came_up_as(r: &Row, f: &File, percent: f64, word: &str) -> Result<(f64, f64), String> {
    let name = &r.channel;
    if r.ends != (false, false) {
        return Err(format!("{name} reaches the ADC full scale, so it may be clipped and its settled level is not known."));
    }
    let Some(m) = &r.measured else { return Err(format!("{name}: {}", r.why)) };
    let Some(top) = m.settled.1 else { return Err(format!("{name} never reaches a settled level in this capture, so its {percent} % point is not known.")) };
    let base = m.settled.0.unwrap_or(m.min);
    let span = top - base;
    let mut apart: Vec<f64> = r.samples.windows(2).map(|w| (w[1] - w[0]).abs()).collect();
    apart.sort_by(f64::total_cmp);
    let noise = apart.get(apart.len() / 2).copied().unwrap_or(0.);
    if r.unsure == ONE_STEP || span.partial_cmp(&0.) != Some(std::cmp::Ordering::Greater) || span < 8. * r.step || span < 10. * noise {
        return Err(format!("{name} has no clear rise to a settled level, so there is no {percent} % point to time. It may have been up all the time, or never came up."));
    }
    let (y, x) = (&r.samples, &f.time);
    let level = base + percent / 100. * span;
    if y.len() != x.len() || y.is_empty() {
        return Err(format!("{name} has no time for every sample."));
    }
    if y[0] >= level {
        return Err(format!("{name} was already {word} when the capture began, so its rise is not in the file."));
    }
    // It counts as down again below half of that level, so that noise around the level is no second rise.
    let rearm = base + percent / 200. * span;
    let (mut armed, mut ups) = (true, vec![]);
    for i in 1..y.len() {
        if armed && y[i] >= level {
            let (a, b) = (y[i - 1] - level, y[i] - level);
            ups.push(x[i - 1] + (x[i] - x[i - 1]) * (-a) / (b - a));
            armed = false;
        } else if y[i] <= rearm {
            armed = true;
        }
    }
    match ups.len() {
        0 => Err(format!("{name} never reaches {percent} % of the way from its low level to its settled level in this capture.")),
        1 => {
            if let Some(why) = lone_words(r).or_else(|| (r.cycles.begins == Some(true)).then(|| format!("{name}: {}", cycles::BEGINS))) {
                return Err(why);
            }
            match cycles::unsettled(&r.cycles, true) {
                None => Ok((ups[0], 0.)),
                Some((most, why)) if most.is_infinite() => Err(format!("{name}: {why}")),
                // As for a rise time: the way from 10 % on may be this much longer.
                Some((most, _)) => {
                    let start = (0..y.len()).rev().find(|i| x[*i] < ups[0] && y[*i] <= base + 0.1 * span).unwrap_or(0);
                    Ok((ups[0], (most - 1.) * (ups[0] - x[start])))
                }
            }
        }
        n => Err(format!("{name} rises {n} times, so there is no one time at which it came up.")),
    }
}

/// What a delay from or to such a rail says when its limit is this close. `later` is how much later the two may have been.
fn close_words(what: &str, dt: f64, later: f64) -> String {
    let one = format!("{what} is within one sample interval of the limit. One interval is {}.", quarter_report::text(dt, "s"));
    if later > 0. { format!("{one} A channel still goes up a little where the capture ends, and that leaves another {} open.", quarter_report::text(later, "s")) } else { one }
}

/// What to do when the two channels of a limit lie in two files. Some scopes write one file for each channel.
const ONE_FILE: &str = "Save both channels in one file. If your scope writes one file for each channel, and both are of the same acquisition, make one table with the columns Time (s), CH1 (V), CH2 (V) and save it as .csv in a folder of its own.";

/// How late `row` comes up after the channel the limit names, held against the delays that the line allows.
fn judge_rail(l: &Limit, rl: &Rail, rows: &[Row], files: &[File], file: usize, row: usize, rule: Rule) -> Judged {
    let no = Judged::open;
    let f = &files[file];
    if let Some(why) = f.broken() {
        return no(why.clone());
    }
    if !f.timed || f.assumed {
        return no("The file gives no time, or no unit for it, so a delay between rails cannot be held. Name the unit in the time column, such as Time (s).".into());
    }
    if let Some(why) = f.time_differs() {
        return no(why.into());
    }
    let firsts = named(rows, f, file, &rl.after);
    let first = match firsts.as_slice() {
        [k] => *k,
        [] => {
            let mut other: Vec<&str> = rows.iter().filter(|r| r.file != file && same_name(&rl.after, &r.channel)).map(|r| files[r.file].name.as_str()).collect();
            other.dedup();
            return no(if other.is_empty() {
                let all: Vec<&str> = rows.iter().filter(|r| r.file == file).map(|r| r.channel.as_str()).collect();
                format!("This file has {}, no {}.", if all.is_empty() { "no channel".to_string() } else { all.join(", ") }, rl.after)
            } else {
                format!("{} is in {}, not in this file. Two files have clocks of their own, so the delay between their channels cannot be measured. {ONE_FILE}", rl.after, other.join(", "))
            });
        }
        _ => return no(format!("{} names more than one channel of this file.", rl.after)),
    };
    // "C1 after CH1" is one channel under two names, and nothing is ever late to itself.
    if first == row {
        return no(format!("{} and {} are the same channel of this file, so there is no delay between two rails.", l.of, rl.after));
    }
    let ((t1, late1), (t2, late2)) = match (came_up(&rows[first], f, rl.percent), came_up(&rows[row], f, rl.percent)) {
        (Ok(a), Ok(b)) => (a, b),
        (Err(e), _) | (_, Err(e)) => return no(e),
    };
    let (delay, later) = (t2 - t1, late1 + late2);
    let doubt = every(f) + later;
    let why = close_words("The delay", every(f), later);
    Judged::new(delay, format!("{}, after {}", shown(delay, l), rows[first].channel), rule.hold(delay, doubt, l.least, l.most, &why), doubt).at(vec![t1, t2]).beside(first)
}

/// Reads and measures every table in a folder, or the one file that is named, and holds it against the limits.
pub fn bench(folder: &Path, ask: Ask) -> Result<Bench, String> {
    bench_by(folder, ask, None)
}

/// The same with the limits of a file that a person named. When it lies between the captures it is no capture that was left out,
/// whatever its ending is, and a file with nearly the name limits.txt is not asked about.
pub fn bench_by(at: &Path, ask: Ask, named: Option<&Path>) -> Result<Bench, String> {
    let mut l = list(at)?;
    if let Some(named) = named {
        l.near = None;
        // By its folder and its name. Where a link between the captures leads is not asked, as in [`tables_in`].
        let parent = |p: &Path| quarter_report::place::real(folder_of(p)).ok();
        if let (false, Some(name)) = (l.alone, named.file_name().filter(|_| parent(named).is_some_and(|p| Some(p) == parent(at)))) {
            let name = name.to_string_lossy();
            l.all.retain(|e| !(e.name == name || cfg!(windows) && e.name.eq_ignore_ascii_case(&name)));
        }
    }
    let mut b = read_listed(folder_of(at), l, &AtomicBool::new(false), &|_, _| {})?;
    b.hold(ask);
    Ok(b)
}

/// Whether a file that is not named .csv or .tsv may still be a capture: a text or data file, or a name with csv in it.
pub fn looks_like_capture(name: &str) -> bool {
    let low = name.to_lowercase();
    if low.ends_with('/') || low.starts_with("readme") || low.starts_with("notes") || low.starts_with("limits") || low == crate::power::RAILS {
        return false;
    }
    low.contains(".csv") || low.contains(".tsv") || ["txt", "dat", "tab", "text", "asc", "prn", "lvm"].iter().any(|e| low.ends_with(&format!(".{e}")))
}

fn is_table(p: &Path) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case("csv") || e.eq_ignore_ascii_case("tsv"))
}

/// How many captures lie in a folder and the folders in it, as far as a person would put them: tables, and files as a scope
/// saves them, also those that are not read. A link counts by its own name. Where it leads is never asked: that can be a
/// different computer, and Windows signs in there when it is asked.
fn tables_in(folder: &Path, deep: usize) -> usize {
    let Ok(d) = std::fs::read_dir(folder) else { return 0 };
    d.flatten().take(10_000).map(|f| {
        let p = f.path();
        // The kind of the entry itself, and not of what a link leads to.
        match f.file_type() {
            Err(_) => 0,
            Ok(t) if t.is_dir() => if deep > 0 { tables_in(&p, deep - 1) } else { 0 },
            Ok(_) => usize::from(is_table(&p) || p.file_name().is_some_and(|n| { let n = n.to_string_lossy(); crate::isf::is_isf(&n) || crate::sealed::by_name(&n).is_some() })),
        }
    }).sum()
}

/// One thing in a folder of captures, by its name.
struct Entry {
    name: String,
    path: PathBuf,
    what: Kept,
}

enum Kept {
    /// A folder in it with so many tables.
    Inside(usize),
    /// No table: a picture, a folder without tables.
    Other,
    /// A table, or a file as a scope saves it.
    Capture,
}

/// The folder with the limits, the setup and the masks of what is named: a folder of captures, or one capture in it.
pub fn folder_of(at: &Path) -> &Path {
    if at.is_file() { at.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new(".")) } else { at }
}

/// A list of limits beside the captures whose name is nearly right, such as Limits.txt or limits.txt.txt. It is not read. A
/// folder with such a name is no list. Where a link leads is not asked, as in [`tables_in`].
fn near_limits(folder: &Path) -> Option<String> {
    let mut near: Vec<String> = std::fs::read_dir(folder).ok()?.flatten().filter(|f| f.file_type().is_ok_and(|t| !t.is_dir())).map(|f| f.file_name().to_string_lossy().into_owned()).filter(|n| {
        let low = n.to_lowercase();
        n != LIMITS && [LIMITS, "limits.txt.txt", "limit.txt", "limits", "limits.md", "limits.csv"].contains(&low.as_str())
    }).collect();
    near.sort();
    near.into_iter().next()
}

/// What lies in a folder of captures, before any capture is read.
struct Listed {
    /// One file was named.
    alone: bool,
    near: Option<String>,
    setup: Setup,
    math_text: String,
    power_text: String,
    power_lab: Option<(String, crate::lab::Table)>,
    masks: Vec<(String, Result<String, String>)>,
    all: Vec<Entry>,
}

/// Of a folder, or of one capture: then what lies beside it to be used with it is listed too, and nothing else is.
fn list(at: &Path) -> Result<Listed, String> {
    let (folder, alone) = (folder_of(at), at.is_file());
    let setup = read_setup(folder)?;
    let math_text = math::read(folder)?;
    if let Err(e) = math::parse(&math_text) {
        return Err(format!("{} has errors, so nothing was checked:\n{e}", math::MATH));
    }
    let power_text = crate::power::read(folder)?;
    if let Err(e) = crate::power::parse(&power_text) {
        return Err(format!("{} has errors, so nothing was checked:\n{e}", crate::power::RAILS));
    }
    let mut paths: Vec<_> = std::fs::read_dir(folder).map_err(|e| format!("{}: {e}", folder.display()))?.filter_map(|f| f.ok().map(|f| f.path())).collect();
    paths.sort();
    // The lab table beside a plan holds the meter's rows for it: it is no capture.
    let lab_of = |p: &Path| !power_text.is_empty() && p.file_name().is_some_and(|n| n.to_string_lossy().to_lowercase().ends_with(".lab.csv"));
    let mut power_lab = None;
    if let Some(p) = paths.iter().find(|p| lab_of(p)) {
        let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let text = quarter_report::read_file(p, csv::LARGEST_CAPTURE).map_err(|e| format!("{name}: {e}"))?;
        power_lab = Some((name, crate::lab::Table::parse(&String::from_utf8_lossy(&text))));
    }
    let (mut all, mut masks) = (vec![], vec![]);
    for path in paths {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        // Masks are used with a capture that is named by itself. Everything else is not its business, and may be much.
        if alone && !name.to_ascii_lowercase().ends_with(mask_test::ENDING) {
            continue;
        }
        // The limits of this folder are no capture that was left out, nor is what was handed over from it.
        if name.starts_with('.') || name == LIMITS || name == SETUP || name == crate::power::RAILS || name == math::MATH || lab_of(&path) || [".quarter.txt", ".quarter.half"].iter().any(|e| name.to_ascii_lowercase().ends_with(e)) {
            continue;
        }
        if path.is_dir() {
            match tables_in(&path, 3) {
                0 => all.push(Entry { name: format!("{name}/"), path, what: Kept::Other }),
                n => all.push(Entry { name, path, what: Kept::Inside(n) }),
            }
            continue;
        }
        if name.to_ascii_lowercase().ends_with(mask_test::ENDING) {
            let text = quarter_report::read_text(&path, mask_test::LARGEST).map_err(|e| e.to_string());
            masks.push((name, text));
            continue;
        }
        // A scope's own file that is not read is a capture all the same: it is listed as not read, with what to do about it.
        let sealed = crate::sealed::by_name(&name).is_some() || crate::sealed::marked_file(&path);
        let capture = is_table(&path) || crate::isf::is_isf(&name) || crate::isf::is_picture(&name) || crate::binwave::is_bin(&name) || sealed;
        all.push(Entry { name, path, what: if capture { Kept::Capture } else { Kept::Other } });
    }
    // Who names a file says that it is a capture, whatever its ending is.
    if alone {
        all.push(Entry { name: at.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(), path: at.to_path_buf(), what: Kept::Capture });
    }
    let near = if folder.join(LIMITS).exists() { None } else { near_limits(folder) };
    Ok(Listed { alone, near, setup, math_text, power_text, power_lab, masks, all })
}

/// How long the captures of a folder are together, for how far a reading is.
fn length(all: &[Entry]) -> u64 {
    all.iter().filter(|e| matches!(e.what, Kept::Capture)).filter_map(|e| std::fs::metadata(&e.path).ok()).map(|m| m.len()).sum()
}

/// What a folder of captures is, byte for byte, without what was measured in it: the name and the sum of each file, and
/// what else lies there. Two that are equal are readings of the same files.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Prints {
    files: Vec<(String, String)>,
    others: Vec<String>,
    math_text: String,
    power_text: String,
    power_lab: Option<(String, crate::lab::Table)>,
    masks: Vec<(String, Result<String, String>)>,
}

/// Of a folder that was read.
pub fn prints(b: &Bench) -> Prints {
    Prints { files: b.files.iter().map(|f| (f.name.clone(), f.sha256.clone())).collect(), others: b.others.clone(), math_text: b.math_text.clone(), power_text: b.power_text.clone(), power_lab: b.power_lab.clone(), masks: b.masks.clone() }
}

/// Of a folder, or one capture, as it is on the disk now. Every capture is summed and none is parsed. `told` hears the bytes that were
/// summed, and of how many.
pub fn prints_on_disk(at: &Path, stop: &AtomicBool, told: &dyn Fn(u64, u64)) -> Result<Prints, String> {
    let l = list(at)?;
    let (total, mut before) = (length(&l.all), 0);
    let mut p = Prints { math_text: l.math_text, power_text: l.power_text, power_lab: l.power_lab, masks: l.masks, ..Prints::default() };
    for e in l.all {
        if stop.load(Ordering::Relaxed) {
            return Err(STOPPED.into());
        }
        match e.what {
            Kept::Other => p.others.push(e.name),
            Kept::Inside(_) => p.files.push((e.name, String::new())),
            Kept::Capture => {
                // One that cannot be read, or is over the limit, has no sum, as in a reading.
                let print = quarter_report::door::print(&e.path, csv::LARGEST_CAPTURE, stop, &|n| told(before + n, total));
                let sum = match print {
                    Ok(x) => {
                        before += x.size;
                        x.sha256
                    }
                    Err(_) if stop.load(Ordering::Relaxed) => return Err(STOPPED.into()),
                    Err(_) => String::new(),
                };
                p.files.push((e.name, sum));
            }
        }
    }
    Ok(p)
}

/// Reads and measures every table in a folder, or the one file that is named. Folders in it are not looked into, and one with tables is named as not read.
pub fn read(folder: &Path) -> Result<Bench, String> {
    read_with(folder, &AtomicBool::new(false), &|_, _| {})
}

/// The same, which can be stopped: then there is no reading at all, and never one of some of the files. `told` hears the
/// bytes that were read, and of how many. The flag is looked at while a file is read, and between two files.
pub fn read_with(at: &Path, stop: &AtomicBool, told: &dyn Fn(u64, u64)) -> Result<Bench, String> {
    read_listed(folder_of(at), list(at)?, stop, told)
}

/// One capture by itself, read and measured as in its folder. Nothing else in the folder is opened.
pub fn read_one(file: &Path) -> Result<Bench, String> {
    read_one_with(file, &AtomicBool::new(false))
}

/// The same, which can be stopped.
pub fn read_one_with(file: &Path, stop: &AtomicBool) -> Result<Bench, String> {
    let name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let all = vec![Entry { name, path: file.to_path_buf(), what: Kept::Capture }];
    let l = Listed { alone: true, near: None, setup: Setup::default(), math_text: String::new(), power_text: String::new(), power_lab: None, masks: vec![], all };
    read_listed(file.parent().unwrap_or(Path::new("")), l, stop, &|_, _| {})
}

/// The sign in a number that has one, a point or a comma, and whether it is surely the one for the decimals. "3.290" can also be
/// 3290 with a sign for the thousands. "0.290", "3.29" and "3.290E+00" cannot.
fn sign_in(cell: &str) -> Option<(char, bool)> {
    let t = cell.trim_start_matches(['+', '-']);
    let (i, sign) = t.char_indices().find(|c| matches!(c.1, '.' | ','))?;
    let (whole, part) = (&t[..i], &t[i + 1..]);
    if part.contains(['.', ',']) || t.replace(sign, ".").parse::<f64>().is_err() {
        return None;
    }
    let thousands = part.len() == 3 && part.bytes().all(|b| b.is_ascii_digit()) && (1..=3).contains(&whole.len()) && !whole.starts_with('0');
    Some((sign, !thousands))
}

/// Why nobody can tell the numbers of a table that is split at semicolons or tabs: a column has "3.290", nothing in that column
/// says that its point is for the decimals, and another number of the file has a comma, whatever that one is for. Or the other way
/// round. Read the wrong way it is 1000 times too small. `samples` is how many rows of data there are: what stands above them does not count.
fn two_signs(text: &str, samples: usize) -> Option<String> {
    let split = csv::sniff_table(text);
    if split == ',' || !text.contains(',') || !text.contains('.') {
        return None;
    }
    let rows = || text.lines().filter(|l| l.bytes().any(|b| b.is_ascii_digit()));
    // For each column, first of the comma and then of the point: whether it is surely for the decimals, and a cell that leaves it open.
    let mut columns: Vec<[(bool, Option<&str>); 2]> = vec![];
    for line in rows().skip(rows().count().saturating_sub(samples)) {
        for (i, cell) in line.split(split).enumerate() {
            let cell = cell.trim().trim_matches('"');
            let Some((sign, sure)) = sign_in(cell) else { continue };
            if columns.len() <= i {
                columns.resize(i + 1, [(false, None); 2]);
            }
            let one = &mut columns[i][usize::from(sign == '.')];
            if sure {
                one.0 = true;
            } else if one.1.is_none() {
                one.1 = Some(cell);
            }
        }
    }
    [(0usize, "point"), (1, "comma")].into_iter().filter(|(k, _)| columns.iter().any(|c| c[1 - *k].0 || c[1 - *k].1.is_some())).find_map(|(k, other)| {
        let (i, cell) = columns.iter().enumerate().find_map(|(i, c)| c[k].1.filter(|_| !c[k].0).map(|cell| (i, cell)))?;
        Some(format!("column {} has \"{cell}\", and other numbers in the file have a {other}, so it can be {} or {}. Save the file again without a sign for the thousands", i + 1, cell.replace(['.', ','], ""), cell.replace(',', ".")))
    })
}

fn read_listed(folder: &Path, l: Listed, stop: &AtomicBool, told: &dyn Fn(u64, u64)) -> Result<Bench, String> {
    let (total, mut before) = (length(&l.all), 0);
    let mut b = Bench { folder: folder.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(), alone: l.alone, near: l.near, setup: l.setup, math_text: l.math_text, power_text: l.power_text, power_lab: l.power_lab, masks: l.masks, ..Bench::default() };
    let math = math::parse(&b.math_text)?;
    // Folders in it with tables, and how many.
    let mut inside: Vec<String> = vec![];
    for Entry { name, path: p, what } in l.all {
        if stop.load(Ordering::Relaxed) {
            return Err(STOPPED.into());
        }
        if matches!(what, Kept::Other) {
            b.others.push(name);
            continue;
        }
        let mut file = File { name, sha256: String::new(), refused: None, time: vec![], notes: vec![], empty: vec![], timed: true, assumed: false, cut: None, missing: None, unproven: None };
        if let Kept::Inside(n) = what {
            inside.push(format!("{} ({n})", file.name));
            file.refused = Some(format!("a subfolder with {n} capture{}. It was not read. Open it separately", if n == 1 { "" } else { "s" }));
            b.files.push(file);
            continue;
        }
        let (isf, picture, bin) = (crate::isf::is_isf(&file.name), crate::isf::is_picture(&file.name), crate::binwave::is_bin(&file.name));
        let i = b.files.len();
        let opened = quarter_report::door::open(&p, csv::LARGEST_CAPTURE, stop, &|n| told(before + n, total));
        if stop.load(Ordering::Relaxed) {
            return Err(STOPPED.into());
        }
        // One that is too large to open is told what to do about it too. Of a .wfm nobody knows the kind before it is open.
        let opened = opened.map_err(|e| crate::sealed::by_name(&file.name).filter(|_| !file.name.to_lowercase().ends_with(".wfm")).unwrap_or(e));
        let read = opened.and_then(|o| {
            let bytes = o.bytes;
            before += o.print.size;
            file.sha256 = o.print.sha256;
            if let Some(why) = crate::sealed::why(&file.name, &bytes) {
                return Err(why);
            }
            file.unproven = crate::proof::unproven(&file.name, &bytes);
            if crate::wfm::is_wfm(&bytes) {
                let (c, at_ends) = crate::wfm::read(&file.name, &bytes)?;
                return Ok((c, vec![], Some(at_ends)));
            }
            // Split as a spreadsheet writes a table, and with its decimal commas read: "0,5" in a file split at semicolons.
            if picture {
                return Err(crate::isf::PICTURE.to_string());
            }
            if isf {
                let (c, at_ends) = crate::isf::read_ends(&bytes)?;
                return Ok((c, vec![], Some(at_ends)));
            }
            if bin {
                return Ok((crate::binwave::read(&bytes)?, vec![], None));
            }
            // Straight into columns of numbers: of the rows, only those at the top are kept.
            let text = String::from_utf8_lossy(&bytes);
            let (mut c, rows) = scope::read_table_text(&text).map_err(|e| e.message)?;
            if let Some(why) = two_signs(&text, c.time.len()) {
                return Err(why);
            }
            file.cut = (!c.whole).then(|| scope::swallowed(&c.notes).unwrap_or("The file was cut off.").to_string());
            if let Some(why) = scope::last_row_open(&mut c, &rows, quarter_report::ends_its_line(&bytes)) {
                file.cut = Some(why.into());
            }
            Ok((c, rows, None))
        });
        match read {
            Err(e) => file.refused = Some(e),
            Ok((c, _, _)) if c.channels.is_empty() => {
                file.refused = Some(if c.empty.is_empty() { "it has a time and no channel".into() } else { format!("it has a time and no channel with a number. {} {}: empty, not checked", if c.empty.len() == 1 { "Column" } else { "Columns" }, c.empty.join(", ")) });
                (file.notes, file.empty) = (c.notes, c.empty);
            }
            Ok((c, _, _)) if c.time.windows(2).any(|w| w[1] <= w[0]) => file.refused = Some(format!("its time does not go forward on every row{}", scope::torn(&c.notes).map_or(String::new(), |why| format!(". {}", why.trim_end_matches('.'))))),
            Ok((c, rows, at_ends)) => {
                file.timed = c.time_unit.as_deref() == Some("s");
                file.assumed = c.notes.iter().any(|n| n == scope::SECONDS_ASSUMED);
                let torn = scope::torn(&c.notes).map(String::from);
                for ch in c.channels {
                    let lost = ch.samples.iter().filter(|v| !v.is_finite()).count();
                    let measured = measure::capture(&c.time, &ch.samples);
                    let why = match (&measured, lost) {
                        (Some(_), _) => String::new(),
                        (None, 0) => "There are too few samples.".into(),
                        (None, _) if torn.is_some() => torn.clone().unwrap_or_default(),
                        (None, 1) => "1 sample has no number: empty, or beyond the screen.".into(),
                        (None, n) => format!("{n} samples have no number: empty, or beyond the screen."),
                    };
                    let unit = ch.unit.as_deref().and_then(scope::unit).map_or(String::new(), |u| u.1.into());
                    let levels = levels(&ch.samples);
                    let division = scope::division(&rows, &ch.name);
                    let seen = ends(&levels, division);
                    // A scope's own file says it by its codes (`at_ends`). None: a file without them.
                    let by_code = at_ends.unwrap_or_default();
                    let ends = (seen.0 || by_code.0, seen.1 || by_code.1);
                    let (step, mut unsure) = step(&ch.samples, &levels, division, measured.as_ref().is_some_and(|m| m.periods >= 5 && m.left_out.is_none()));
                    // 0 and 1 without a unit are a line of a logic analyzer.
                    let logic = unit.is_empty() && levels.iter().all(|v| *v == 0. || *v == 1.);
                    let flat = if logic || at_ends.is_some() || range_known(&levels, division) { (false, false) } else { flat(&ch.samples, &levels, step, unsure) };
                    let flat = (flat.0 && !ends.0, flat.1 && !ends.1);
                    if logic {
                        unsure = "";
                    }
                    let (rises, cycles) = edges(&c.time, &ch.samples, measured.as_ref(), step, unsure);
                    b.rows.push(Row { file: i, channel: ch.name, unit, given: false, measured, rises, cycles, ends, flat, step, unsure, why, samples: ch.samples, band: None, range: 0., probe: None });
                }
                (file.time, file.notes, file.empty) = (c.time, c.notes, c.empty);
                for m in &math {
                    match math::row(m, i, &b.rows, &file, 0., None) {
                        Ok(r) => {
                            file.notes.push(format!("Math: {}", m.text));
                            file.notes.extend(math::total(&r, &file).map(|t| format!("Math: {t}")));
                            b.derived.push((b.rows.len(), m.clone()));
                            b.rows.push(r);
                        }
                        Err(why) => file.notes.push(format!("Math: {} was not made. {why}", m.name)),
                    }
                }
                file.notes.extend(b.rows.iter().filter(|r| r.file == i).filter_map(|r| Some((&r.channel, r.measured?.left_out?))).map(|(name, out)| {
                    format!("{name}: the {} {} far from the rest of the waveform. The high and low level, the frequency, the mean and the RMS are without {}. Max and min include {}.", out.words(), if out.samples == 1 { "is" } else { "are" }, if out.samples == 1 { "it" } else { "them" }, if out.samples == 1 { "it" } else { "them" })
                }));
                let holes = gaps::holes(&file.time);
                if let Some(h) = holes.first() {
                    let mut why = missing(*h, file.timed);
                    if uneven(&file.time) {
                        why += SIMULATED;
                    }
                    file.notes.push(match holes.len() { 1 => why.clone(), n => format!("{why} It is the first of {n} holes.") });
                    file.missing = Some(why);
                }
            }
        }
        b.files.push(file);
    }
    for i in 0..b.files.len() {
        let same: Vec<String> = b.files.iter().filter(|o| same_file(&b.files[i], o)).map(|o| o.name.clone()).collect();
        if !same.is_empty() {
            b.files[i].notes.push(format!("This is the same capture as {}, byte for byte.", same.join(", ")));
        }
    }
    // A folder of folders has no capture of its own.
    if !b.files.is_empty() && inside.len() == b.files.len() {
        return Err(format!("the captures lie in folders inside it: {}. Measure each by itself, or put the files into one folder", inside.join(", ")));
    }
    if b.files.is_empty() {
        return Err(format!("{} has no table (.csv or .tsv) in it. Save the captures of your scope there as CSV, or use the folder that they are in", folder.display()));
    }
    Ok(b)
}

/// "CH 1", "ch1" and "CH1" are one name, as [`quarter_report::limits::same_name`] says, but a sign at either end belongs to
/// it: `+12V` and `-12V`, `D+` and `D-` are two rails and two lines, and a limit of one is no limit of the other. Where a
/// pattern has `*` at an end, that end may be anything.
pub(crate) fn same_name(a: &str, b: &str) -> bool {
    let sign = |c: Option<char>| c.filter(|c| matches!(c, '+' | '-'));
    let (a, b) = (a.trim(), b.trim());
    let first = a.starts_with('*') || sign(a.chars().next()) == sign(b.chars().next());
    let last = a.ends_with('*') || sign(a.chars().next_back()) == sign(b.chars().next_back());
    first && last && same_inside(a, b) && quarter_report::limits::same_name(a, b)
}

/// The signs inside the brackets of two names: `V(+12V)` is not `V(-12V)`, and `V(out+)` is not `V(out-)`. No sign in front is a
/// plus. A pattern asks for a sign only where it writes one. Names without brackets at the end have none to compare.
fn same_inside(a: &str, b: &str) -> bool {
    let inside = |s: &str| s.strip_suffix(')').and_then(|s| s.split_once('(')).map(|x| x.1.trim().replace('\u{2212}', "-"));
    let (Some(x), Some(y)) = (inside(a), inside(b)) else { return true };
    let sign = |c: Option<char>| c.filter(|c| matches!(c, '+' | '-'));
    let ((x0, x1), (y0, y1)) = ((sign(x.chars().next()), sign(x.chars().next_back())), (sign(y.chars().next()), sign(y.chars().next_back())));
    if a.contains('*') {
        return x0.is_none_or(|c| y0 == Some(c)) && x1.is_none_or(|c| y1 == Some(c));
    }
    x0.unwrap_or('+') == y0.unwrap_or('+') && x1 == y1
}

/// "CH1", "Channel 1", "C1" and, as Keysight writes it, "1" are the first channel.
fn number(name: &str) -> Option<String> {
    let n: String = name.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase();
    let n = ["channel", "ch", "c"].iter().find_map(|p| n.strip_prefix(p)).unwrap_or(&n);
    (!n.is_empty() && n.chars().all(|c| c.is_ascii_digit())).then(|| n.trim_start_matches('0').to_string())
}

/// The channels of one file that a name means: those that are called so, or else the one with the same number.
/// A name that belongs to a channel without a value means that one, and no other with its number.
pub(crate) fn named(rows: &[Row], f: &File, file: usize, of: &str) -> Vec<usize> {
    let here = || rows.iter().enumerate().filter(|(_, r)| r.file == file);
    let exact: Vec<usize> = here().filter(|(_, r)| same_name(of, &r.channel)).map(|(i, _)| i).collect();
    if !exact.is_empty() || number(of).is_none() || f.empty.iter().any(|e| same_name(of, e)) {
        return exact;
    }
    here().filter(|(_, r)| number(&r.channel) == number(of)).map(|(i, _)| i).collect()
}

/// Why a file has nothing under the name of a channel: a column without a value, or no such column.
pub(crate) fn without(f: &File, of: &str) -> String {
    f.empty.iter().find(|e| same_name(of, e) || number(of).is_some() && number(of) == number(e)).map_or_else(|| format!("This file has no {of}."), |e| f.gone(e))
}

/// "This file has CH2 and CH4, no CH1."
fn lacks(rows: &[Row], files: &[File], file: usize, l: &Limit) -> String {
    let of = l.of.as_str();
    let all: Vec<&str> = rows.iter().filter(|r| r.file == file).map(|r| r.channel.as_str()).collect();
    let has = match all.as_slice() {
        [] => "no channel".to_string(),
        [a] => a.to_string(),
        [first @ .., last] if all.len() <= 6 => format!("{} and {last}", first.join(", ")),
        _ => format!("{} and {} more", all[..5].join(", "), all.len() - 5),
    };
    // A column of that name that has a name and no number: that is what is wrong with it, not that the file lacks it.
    if let Some(e) = files[file].empty.iter().find(|e| same_name(of, e) || number(of).is_some() && number(of) == number(e)) {
        return files[file].gone(e);
    }
    let bare: String = of.chars().filter(|c| c.is_alphanumeric()).collect();
    // A name that fits the files with this channel, when they carry it in their names.
    let named_so = !bare.is_empty() && rows.iter().any(|r| same_name(of, &r.channel) && files[r.file].name.to_lowercase().contains(&bare.to_lowercase())) && !files[file].name.to_lowercase().contains(&bare.to_lowercase());
    let way = if named_so { format!(" To check only some files, put the file name before the limit, such as *{bare}*.csv: {of} {} ...", l.what.to_lowercase()) } else { " To check only some files, put the file name before the limit.".into() };
    format!("This file has {has}, no {of}.{}", if l.file.is_none() { &way } else { "" })
}

/// Whether a rail without a current channel rises before its largest drop, by half of that drop or more: a power-up that rings, or a
/// load that is let go. The drop is then a part of the ringing and no load step, and the peak before it was not looked at. Not when the
/// rail stood at its settled level for a tenth of the capture right before the drop: then nothing of the rise is in it.
fn rose_first(rows: &[Row], f: &File, file: usize, row: usize) -> bool {
    let (name, y) = (&rows[row].channel, &rows[row].samples);
    // The current says where the step is, under the same two names as in `load_step`.
    if [format!("I({name})"), format!("{name} current")].iter().any(|n| !named(rows, f, file, n).is_empty()) {
        return false;
    }
    // The same drop as in `load_step`: the first of the steepest falls over four samples.
    let falls: Vec<f64> = y.windows(5).map(|w| w[0] - w[4]).collect();
    let big = falls.iter().copied().fold(0., f64::max);
    let Some(at) = falls.iter().position(|v| *v >= 0.99 * big) else { return false };
    let (mut least, mut top, mut rise) = (f64::INFINITY, f64::NEG_INFINITY, 0f64);
    for v in &y[..=at] {
        least = least.min(*v);
        top = top.max(*v);
        rise = rise.max(*v - least);
    }
    let low = y[at..].iter().copied().fold(f64::INFINITY, f64::min);
    // Within the band of a recovery, and within a quarter of the dip: the peak of a ring that dies away is over half of its first drop.
    let tail = (y.len() / 10).max(5);
    let level = load_step::middle(&y[y.len() - tail..]);
    let near = (load_step::BAND / 100. * level.abs()).min((level - low) / 4.);
    let before = &y[at.saturating_sub(tail)..=at];
    let stood = (load_step::middle(before) - level).abs() <= near && before.iter().all(|v| *v <= level + near);
    !stood && 2. * rise >= top - low
}

fn rose_words(name: &str) -> String {
    format!("{name} rises before its largest drop and does not stand at its settled level in between, as at a power-up or when a load is let go, so that drop is no load step. For the highest voltage write a line such as {name} max <= 6.5 V, or record the load current as I({name}).")
}

impl Bench {
    /// What the limits say of the doubt and of the rule.
    pub(crate) fn by(&self) -> By {
        By { accuracy: self.accuracy, offset: self.offset, rule: self.rule }
    }

    /// Holds what was measured against these limits, in place of those before.
    pub fn hold(&mut self, ask: Ask) {
        (self.limits, self.accuracy, self.units, self.rails, self.bandwidth) = (ask.limits, ask.accuracy, ask.units, ask.rails, ask.bandwidth);
        (self.offset, self.rule, self.gates, self.edges, self.probes, self.phases, self.mask_tests) = (ask.offset, ask.rule, ask.gates, ask.edges, ask.probes, ask.phases, ask.mask_tests);
        let by = self.by();
        self.verdicts.clear();
        let b = self;
        // Back to what the file has.
        for r in b.rows.iter_mut() {
            if let Some(Ok(p)) = r.probe.take() {
                *r = *p.raw;
            }
        }
        let of_file = |p: &Option<String>, f: &File| p.as_ref().is_none_or(|p| fits(p, &f.name));
        for r in b.rows.iter_mut().filter(|r| r.given) {
            (r.unit, r.given) = (String::new(), false);
        }
        // `Time unit s`: only for a file that gives no unit for its time. What the file says itself is used.
        for f in b.files.iter_mut() {
            let given = b.units.iter().any(|u| u.unit == "s" && is_time(&u.of) && of_file(&u.file, &*f));
            for n in f.notes.iter_mut().filter(|n| [scope::SECONDS_ASSUMED, SECONDS_GIVEN].contains(&n.as_str())) {
                f.assumed = !given;
                *n = String::from(if given { SECONDS_GIVEN } else { scope::SECONDS_ASSUMED });
            }
        }
        for u in &b.units {
            for i in (0..b.files.len()).filter(|i| of_file(&u.file, &b.files[*i])) {
                for k in named(&b.rows, &b.files[i], i, &u.of) {
                    // What the file says itself stands.
                    if b.rows[k].unit.is_empty() {
                        (b.rows[k].unit, b.rows[k].given) = (u.unit.into(), true);
                    }
                }
            }
        }
        for p in &b.probes {
            for i in (0..b.files.len()).filter(|i| of_file(&p.file, &b.files[*i])) {
                for k in named(&b.rows, &b.files[i], i, &p.of) {
                    probe::apply(&mut b.rows[k], &b.files[i], p.volts);
                }
            }
        }
        // The channels of math once more, from the channels as they are now: with their probes and units.
        for (k, m) in b.derived.clone() {
            let file = b.rows[k].file;
            match math::again(&m, file, &b.rows, &b.files[file], b.accuracy, b.offset) {
                Ok(mut r) => {
                    // A unit that the limits give it.
                    if r.unit.is_empty() && b.rows[k].given {
                        (r.unit, r.given) = (b.rows[k].unit.clone(), true);
                    }
                    b.rows[k] = r;
                }
                Err(why) => (b.rows[k].measured, b.rows[k].why) = (None, why),
            }
        }
        for r in b.rows.iter_mut() {
            let f = &b.files[r.file];
            r.band = (b.bandwidth > 0.).then(|| {
                if !f.timed || f.assumed {
                    return Err("The file gives no sample interval, so a bandwidth limit cannot be applied.".to_string());
                }
                if let Some(why) = f.time_differs() {
                    return Err(why.to_string());
                }
                measure::band_limited(&f.time, &r.samples, b.bandwidth)
            });
        }
        for (k, l) in b.limits.all.iter().enumerate() {
            let mut any = false;
            for (i, f) in b.files.iter().enumerate().filter(|(_, f)| f.refused.is_none() && of_file(&l.file, f)) {
                any = true;
                let rows = named(&b.rows, f, i, &l.of);
                if rows.is_empty() {
                    b.verdicts.push(Verdict::open(k, Some(i), None, lacks(&b.rows, &b.files, i, l)));
                }
                for row in rows {
                    if let Some(Err(why)) = &b.rows[row].probe {
                        b.verdicts.push(Verdict::open(k, Some(i), Some(row), why.clone()));
                        continue;
                    }
                    let said = match b.rails.iter().find(|r| r.limit == k) {
                        Some(rl) if matches!(rl.kind, Kind::Dip | Kind::Overshoot | Kind::Recover) => {
                            let said = load_step::judge(l, rl, &b.rows, &b.files, i, row, &by);
                            // The dip is still the lowest place after the drop. What rose before it is in neither of the others.
                            if said.answer == Answer::Held && rl.kind != Kind::Dip && rose_first(&b.rows, f, i, row) { Judged::open(rose_words(&b.rows[row].channel)) } else { said }
                        }
                        Some(rl) if rl.kind != Kind::Order => clock_reset::judge(l, rl, &b.rows, &b.files, i, row, &by),
                        Some(rl) => judge_rail(l, rl, &b.rows, &b.files, i, row, by.rule),
                        None => match (b.gates.iter().find(|g| g.limit == k), b.edges.iter().find(|e| e.limit == k), b.phases.iter().find(|p| p.limit == k), b.mask_tests.iter().find(|m| m.limit == k)) {
                            (Some(g), ..) => gate::judge_in(l, g, &b.rows[row], f, &by),
                            (_, Some(e), ..) => edge_time::judge(l, e, &b.rows, &b.files, i, row, &by),
                            (_, _, Some(p), _) => phase::judge(l, p, &b.rows, &b.files, i, row, by.rule),
                            (.., Some(m)) => mask_test::judge(l, m, &b.masks, &b.rows[row], f, &by),
                            _ => judge(l, &b.rows[row], f, &by),
                        },
                    };
                    // These are counted on the levels and the edges of both channels. The others take none from what was measured.
                    let on_edges = b.rails.iter().find(|r| r.limit == k).map_or_else(|| b.edges.iter().any(|e| e.limit == k) || b.phases.iter().any(|p| p.limit == k) || b.mask_tests.iter().any(|m| m.limit == k), |r| !matches!(r.kind, Kind::Dip | Kind::Overshoot | Kind::Recover | Kind::Amplitude));
                    let said = if on_edges { std::iter::once(row).chain(said.other).fold(said, |s, r| with_left_out(l, &b.rows[r], &by, s)) } else { said };
                    let Judged { value, found, answer, doubt, seen, at, other } = said;
                    let found = if by.rule.risky(value, doubt, l.least, l.most, &answer) { format!("{found}, {}", rule::NOTE) } else { found };
                    b.verdicts.push(Verdict { limit: k, file: Some(i), row: Some(row), value, found, answer, doubt, seen, at, other });
                }
                // A limit for every channel, or for a pattern of them (`CH*`), does not pass over a channel that has a name and
                // no value: that channel was not checked, and the answer says so, so that the file never reads as all checked.
                if l.of.contains('*') {
                    for e in f.empty.iter().filter(|e| same_name(&l.of, e)) {
                        b.verdicts.push(Verdict::open(k, Some(i), None, format!("{} To check only some channels, name them in the limit instead of {}.", f.gone(e), l.of)));
                    }
                }
            }
            if !any {
                let lost: Vec<&str> = b.files.iter().filter(|f| of_file(&l.file, f)).map(|f| f.name.as_str()).collect();
                let why = if lost.is_empty() { "No file here has such a name.".to_string() } else { format!("No file that was read has this channel. Not read: {}.", lost.join(", ")) };
                b.verdicts.push(Verdict::open(k, None, None, why));
            }
        }
        crate::power::add(b);
    }
}
