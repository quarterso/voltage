//! `converter.txt`: what a converter has to do, and which file of the folder holds which measurement. One short line each:
//!
//! ```text
//! name 12 V to 3.3 V buck
//! vin 10.8..13.2 V nominal 12 V
//! vout 3.3 V ±2 %
//! rated 5 A
//! efficiency >= 90 % at 2.5 A
//! efficiency >= 80 % from 0.5 A to 5 A
//! efficiency >= 88 % at 5 A with 10.8 V
//! line regulation <= 0.5 %
//! load regulation <= 1 %
//! ripple <= 50 mV
//! phase margin >= 45 °
//! gain margin >= 10 dB
//! inrush <= 3 A
//! soft-start 2..6 ms
//! start overshoot <= 3 %
//! switch rating 30 V
//! dead time 10..60 ns
//! accuracy vin 0.05 % iin 0.2 % + 1 mA vout 0.05 % iout 0.2 % scope 2 %
//! file table efficiency.csv
//! file loop loop.csv phase margin
//! file start start.csv output VOUT input I(VIN) from EN
//! file ripple ripple.csv output VOUT bandwidth 20 MHz
//! file switch switch.csv node SW probe x10 vin 24 V gate HS LS
//! file simulation buck.asc
//! ```
//!
//! On the `file switch` line, `probe x10` behind a channel says the probe setting of that channel: the scope channel was set
//! for the probe that was on it, so the file holds the volts at that point. The switch rating is judged only when the node
//! and a named input channel each have one (an interim rule until a final rule is chosen how a wrong probe setting is caught).
//! `gate HS LS` names the gate drive of the upper and the lower switch; the dead time is judged only from them, and from the
//! node alone it is shown as an estimate (also interim).
//!
//! A bridge has a dead time and no output voltage. A folder whose files hold only gate drives needs no `vin`, `vout` and
//! `rated`, and one `file switch` line for each phase:
//!
//! ```text
//! dead time >= 200 ns at 2.0 V
//! file switch u.csv gate CH5 CH6 phase U
//! file switch v.csv gate CH5 CH6 phase V
//! ```
//!
//! `at 2.0 V` times both gates at that level. Without it each is timed at the middle of its own swing.
//!
//! `sim NAME` at the end of a limit names the `.meas` line of the drawing that works the same number out, such as
//! `ripple <= 50 mV sim vpp`: the two stand side by side with their gap.
//!
//! A line that cannot be read refuses all of them, with its number.

use crate::scope;

/// The file in the folder that keeps the specification.
pub const SPEC: &str = "converter.txt";

/// The loads that an efficiency is asked at.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Loads {
    At(f64),
    Over(f64, f64),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum What {
    /// The output voltage in its tolerance at every measured point. It comes from the `vout` line.
    Output,
    Efficiency { loads: Loads, vin: Option<f64> },
    LineRegulation { load: Option<f64> },
    LoadRegulation { vin: Option<f64>, from: Option<f64> },
    Ripple,
    PhaseMargin,
    GainMargin,
    Inrush,
    SoftStart,
    StartOvershoot,
    SwitchPeak,
    DeadTime,
}

/// The measurements that a file can hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Table,
    Loop,
    Start,
    Ripple,
    Switch,
    Simulation,
}

impl Kind {
    pub const ALL: [Kind; 6] = [Kind::Table, Kind::Loop, Kind::Start, Kind::Ripple, Kind::Switch, Kind::Simulation];

    pub fn word(self) -> &'static str {
        match self { Kind::Table => "table", Kind::Loop => "loop", Kind::Start => "start", Kind::Ripple => "ripple", Kind::Switch => "switch", Kind::Simulation => "simulation" }
    }
}

impl What {
    /// The file that answers it.
    pub fn kind(self) -> Kind {
        match self {
            What::Output | What::Efficiency { .. } | What::LineRegulation { .. } | What::LoadRegulation { .. } => Kind::Table,
            What::PhaseMargin | What::GainMargin => Kind::Loop,
            What::Inrush | What::SoftStart | What::StartOvershoot => Kind::Start,
            What::Ripple => Kind::Ripple,
            What::SwitchPeak | What::DeadTime => Kind::Switch,
        }
    }

    /// As the report calls it.
    pub fn name(self) -> String {
        let a = |v| quarter_report::exact(v, "A");
        let v = |v| quarter_report::exact(v, "V");
        match self {
            What::Output => "Output voltage".into(),
            What::Efficiency { loads, vin } => {
                let from = vin.map_or(String::new(), |x| format!(", {} in", v(x)));
                match loads { Loads::At(x) => format!("Efficiency at {}{from}", a(x)), Loads::Over(x, y) => format!("Efficiency from {} to {}{from}", a(x), a(y)) }
            }
            What::LineRegulation { load } => format!("Line regulation{}", load.map_or(String::new(), |x| format!(" at {}", a(x)))),
            What::LoadRegulation { vin, from } => format!("Load regulation{}{}", from.map_or(String::new(), |x| format!(" from {}", a(x))), vin.map_or(String::new(), |x| format!(", {} in", v(x)))),
            What::Ripple => "Output ripple, peak to peak".into(),
            What::PhaseMargin => "Phase margin".into(),
            What::GainMargin => "Gain margin".into(),
            What::Inrush => "Inrush current".into(),
            What::SoftStart => "Soft-start time to 90 %".into(),
            What::StartOvershoot => "Start-up overshoot".into(),
            What::SwitchPeak => "Switch node peak".into(),
            What::DeadTime => "Dead time before the rise".into(),
        }
    }
}

/// One thing that is asked, with its limit in plain units.
#[derive(Debug, Clone, PartialEq)]
pub struct Want {
    pub text: String,
    pub what: What,
    pub least: Option<f64>,
    pub most: Option<f64>,
    pub unit: &'static str,
    /// The requirement in brackets at the end of its line: `[PWR-001]`.
    pub requirement: Option<String>,
    /// The `.meas` line of the drawing that gives the same number.
    pub sim: Option<String>,
    /// The level at which a dead time is timed: `at 2.0 V`. None is the middle of the swing of each gate.
    pub at: Option<f64>,
    /// Which of several `file switch` lines answers it.
    pub phase: Option<String>,
}

impl Want {
    /// As the report calls it.
    pub fn name(&self) -> String {
        let what = if self.what == What::DeadTime && (self.at.is_some() || self.phase.is_some()) { "Dead time".into() } else { self.what.name() };
        let phase = self.phase.as_ref().map_or(String::new(), |p| format!(" of phase {p}"));
        format!("{what}{phase}{}", self.at.map_or(String::new(), |v| format!(" at {}", quarter_report::exact(v, "V"))))
    }

    /// Whether this file answers it.
    pub fn is_from(&self, f: &File) -> bool {
        f.kind == self.what.kind() && (self.phase.is_none() || f.leg == self.phase)
    }
}

/// How far an instrument may be off: a part of the reading, and something added.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Accuracy {
    pub part: f64,
    pub plus: f64,
}

impl Accuracy {
    pub fn of(self, reading: f64) -> f64 {
        self.part * reading.abs() + self.plus
    }
}

/// A channel by its name, and the unit when the file gives none.
#[derive(Debug, Clone, PartialEq)]
pub struct Channel {
    pub name: String,
    pub unit: Option<&'static str>,
    /// `probe x10` behind it: the probe setting of the channel, as somebody stated it.
    pub probe: Option<f64>,
}

/// What the phase of a loop sweep means.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// The instrument shows 180° less the lag: the loop is at its edge at 0°.
    Margin,
    /// The phase of the loop gain itself: the loop is at its edge at -180°.
    Raw,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Bandwidth {
    Full,
    Hertz(f64),
}

#[derive(Debug, Clone, PartialEq)]
pub struct File {
    pub kind: Kind,
    pub name: String,
    pub phase: Option<Phase>,
    pub bandwidth: Option<Bandwidth>,
    /// The output, or the switch node.
    pub channel: Option<Channel>,
    pub input: Option<Channel>,
    /// What the soft-start time is counted from.
    pub from: Option<Channel>,
    /// The input voltage while this capture was taken: `vin 24 V` on a `file switch` line.
    pub vin: Option<f64>,
    /// The gate drive of the upper and the lower switch: `gate HS LS` on a `file switch` line.
    pub gates: Option<(Channel, Channel)>,
    /// The phase of a bridge that this capture is of: `phase U` on a `file switch` line.
    pub leg: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Spec {
    pub name: String,
    pub vin: (f64, f64),
    pub nominal: f64,
    pub vout: f64,
    pub rated: f64,
    pub wants: Vec<Want>,
    /// Vin, Iin, Vout, Iout. None when nobody gave it.
    pub meters: [Option<Accuracy>; 4],
    /// A part of the reading.
    pub scope: Option<f64>,
    pub files: Vec<File>,
    /// Only the dead time of gate drives is asked. Then the input, the output and the load are not given, and they are 0.
    pub gates_only: bool,
}

impl Spec {
    pub fn file(&self, k: Kind) -> Option<&File> {
        self.files.iter().find(|f| f.kind == k)
    }
}

/// A unit as it is typed, as a number of its plain unit.
pub fn unit(u: &str) -> Option<(f64, &'static str)> {
    match u.trim() {
        "%" => Some((1., "%")),
        "°" | "deg" | "Deg" | "DEG" | "degree" | "degrees" | "Degrees" => Some((1., "°")),
        "dB" | "db" | "DB" => Some((1., "dB")),
        u => scope::unit(u),
    }
}

/// Where the number ends that a word begins with. "inf" and "nan" are no numbers here.
fn number_end(s: &str) -> usize {
    if s.len() > 64 || !s.starts_with(|c: char| c.is_ascii_digit() || matches!(c, '.' | '-')) {
        return 0;
    }
    (1..=s.len()).rev().filter(|i| s.is_char_boundary(*i)).find(|i| s[..*i].parse::<f64>().is_ok()).unwrap_or(0)
}

/// The words of a line, taken one after the other.
struct Words {
    all: Vec<String>,
    at: usize,
}

impl Words {
    fn of(t: &str) -> Words {
        let mut s = t.replace("+/-", "±").replace("+-", "±").replace('≤', "<=").replace('≥', ">=");
        for k in ["±", "%", "<=", ">=", "..", "°", "+"] {
            s = s.replace(k, &format!(" {k} "));
        }
        Words { all: s.split_whitespace().map(String::from).collect(), at: 0 }
    }

    /// The words of a `file` line: a name with spaces stands in quotes, and its signs are left alone.
    fn plain(t: &str) -> Result<Words, String> {
        let (mut all, mut word, mut quoted, mut any) = (vec![], String::new(), false, false);
        for c in t.chars() {
            if c == '"' {
                (quoted, any) = (!quoted, true);
            } else if c.is_whitespace() && !quoted {
                if any || !word.is_empty() {
                    all.push(std::mem::take(&mut word));
                }
                any = false;
            } else {
                word.push(c);
            }
        }
        if quoted {
            return Err("a quote is not closed".into());
        }
        if any || !word.is_empty() {
            all.push(word);
        }
        Ok(Words { all, at: 0 })
    }

    fn next(&mut self) -> Option<String> {
        let w = self.all.get(self.at).cloned();
        self.at += usize::from(w.is_some());
        w
    }

    /// Takes the next word when it is this one.
    fn is(&mut self, w: &str) -> bool {
        let yes = self.all.get(self.at).is_some_and(|x| x.eq_ignore_ascii_case(w));
        self.at += usize::from(yes);
        yes
    }

    /// Whether the next words are `gate` and a channel, and not a channel called gate.
    fn names_gates(&self) -> bool {
        let keys = ["probe", "in", "input", "vin", "gate", "phase"];
        self.all.get(self.at).is_some_and(|w| w.eq_ignore_ascii_case("gate")) && self.all.get(self.at + 1).is_some_and(|w| !keys.contains(&w.to_lowercase().as_str()))
    }

    fn done(&self) -> Result<(), String> {
        self.all.get(self.at).map_or(Ok(()), |w| Err(format!("\"{w}\" is not understood here")))
    }

    /// "5 A" or "5A" as 5, the plain unit, and what one of the written unit is in it.
    fn quantity(&mut self, want: &[&str], what: &str) -> Result<(f64, &'static str, f64), String> {
        let a = self.next().ok_or_else(|| format!("{what} is missing"))?;
        let end = number_end(&a);
        let v = a[..end].parse::<f64>().ok().filter(|v| v.is_finite() && *v >= 0.).ok_or_else(|| format!("{what} is \"{a}\", and that is no number of 0 or more"))?;
        let u = if end < a.len() { a[end..].to_string() } else { self.next().ok_or_else(|| format!("{what} has no unit"))? };
        let (k, plain) = unit(&u).ok_or_else(|| format!("{what} has the unit \"{u}\", which is not known here"))?;
        if !want.contains(&plain) {
            return Err(format!("{what} has to be in {}, not in {plain}", want.join(" or ")));
        }
        let v = v * k;
        if !v.is_finite() { Err(format!("{what} is too large")) } else { Ok((v, plain, k)) }
    }

    /// "10.8..13.2 V", or one value for both ends. The last says whether it was a range.
    fn span(&mut self, want: &[&str], what: &str) -> Result<(f64, f64, &'static str, bool), String> {
        let from = self.at;
        let first = self.next().unwrap_or_default();
        // The unit is named once, at the end.
        if number_end(&first) == first.len() && !first.is_empty() && self.is("..") {
            let (hi, u, k) = self.quantity(want, what)?;
            let lo = first.parse::<f64>().ok().map(|v| v * k).filter(|v| v.is_finite() && *v >= 0.).ok_or_else(|| format!("{what} starts with \"{first}\", and that is no number of 0 or more"))?;
            return if lo < hi { Ok((lo, hi, u, true)) } else { Err(format!("{what}: the lower end comes first")) };
        }
        self.at = from;
        let (lo, u, _) = self.quantity(want, what)?;
        if !self.is("..") {
            return Ok((lo, lo, u, false));
        }
        let (hi, v, _) = self.quantity(want, what)?;
        if u != v || lo >= hi { Err(format!("{what}: the lower end comes first, and both have the same unit")) } else { Ok((lo, hi, u, true)) }
    }

    /// "<= 50 mV", ">= 90 %" or "2..6 ms".
    fn bound(&mut self, want: &[&str], what: &str) -> Result<(Option<f64>, Option<f64>, &'static str), String> {
        if self.is("<=") {
            return self.quantity(want, what).map(|q| (None, Some(q.0), q.1));
        }
        if self.is(">=") {
            return self.quantity(want, what).map(|q| (Some(q.0), None, q.1));
        }
        match self.span(want, what)? {
            (lo, hi, u, true) => Ok((Some(lo), Some(hi), u)),
            _ => Err(format!("{what} needs <=, >= or a range such as 2..6")),
        }
    }
}

#[derive(Default)]
struct Draft {
    name: Option<String>,
    vin: Option<(f64, f64, f64)>,
    vout: Option<(f64, f64, f64)>,
    rated: Option<f64>,
    wants: Vec<Want>,
    meters: [Option<Accuracy>; 4],
    scope: Option<f64>,
    files: Vec<File>,
}

fn above_zero(v: f64, what: &str) -> Result<f64, String> {
    if v > 0. { Ok(v) } else { Err(format!("{what} has to be above 0")) }
}

/// Reads the whole file. One line that cannot be read refuses all, and names its number.
pub fn parse(text: &str) -> Result<Spec, String> {
    let (mut d, mut bad) = (Draft::default(), vec![]);
    for (n, raw) in text.trim_start_matches('\u{feff}').lines().enumerate() {
        let t = raw.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        if let Err(e) = line(t, &mut d) {
            let short: String = t.chars().take(120).collect();
            bad.push(format!("{SPEC} line {}, \"{short}\": {e}", n + 1));
        }
        if bad.len() >= 50 {
            bad.push("There may be more.".into());
            break;
        }
    }
    let given = d.vin.is_some() && d.vout.is_some() && d.rated.is_some();
    let dead = !d.wants.is_empty() && d.wants.iter().all(|w| w.what == What::DeadTime);
    let gates_only = !given && dead && d.files.iter().any(|f| f.kind == Kind::Switch) && d.files.iter().all(|f| f.gates.is_some() || f.kind == Kind::Simulation);
    if gates_only && bad.is_empty() {
        (d.vin, d.vout, d.rated) = (Some((0., 0., 0.)), Some((0., 0., 0.)), Some(0.));
    }
    if bad.is_empty() {
        for (there, line, example) in [(d.vin.is_some(), "vin", "vin 10.8..13.2 V nominal 12 V"), (d.vout.is_some(), "vout", "vout 3.3 V ±2 %"), (d.rated.is_some(), "rated", "rated 5 A")] {
            if !there {
                bad.push(format!("{SPEC} has no {line} line. Write it as: {example}"));
            }
        }
        if dead && !bad.is_empty() {
            bad.push("A folder that holds only gate drives needs none of these lines. Name both gates on each file line, such as: file switch u.csv gate HS LS phase U".into());
        }
    }
    let (Some((lo, hi, nominal)), Some((vout, least, most)), Some(rated), true) = (d.vin, d.vout, d.rated, bad.is_empty()) else { return Err(bad.join("\n")) };
    let mut wants = vec![];
    // The tolerance of the output is held when there is a table to hold it against.
    if d.files.iter().any(|f| f.kind == Kind::Table) {
        wants.push(Want { text: "vout".into(), what: What::Output, least: Some(least), most: Some(most), unit: "V", requirement: None, sim: None, at: None, phase: None });
    }
    // Each phase of a bridge has its own answer.
    for w in d.wants {
        let legs: Vec<&String> = d.files.iter().filter(|f| f.kind == w.what.kind()).filter_map(|f| f.leg.as_ref()).collect();
        if legs.is_empty() {
            wants.push(w);
        } else {
            wants.extend(legs.into_iter().map(|l| Want { phase: Some(l.clone()), ..w.clone() }));
        }
    }
    if wants.is_empty() {
        return Err(format!("{SPEC} asks for nothing: add a limit, such as: efficiency >= 90 % at 2.5 A"));
    }
    Ok(Spec { name: d.name.unwrap_or_default(), vin: (lo, hi), nominal, vout, rated, wants, meters: d.meters, scope: d.scope, files: d.files, gates_only })
}

fn once<T>(slot: &mut Option<T>, v: T, what: &str) -> Result<(), String> {
    if slot.is_some() {
        return Err(format!("{what} is written twice"));
    }
    *slot = Some(v);
    Ok(())
}

fn line(t: &str, d: &mut Draft) -> Result<(), String> {
    let (key, rest) = t.split_once(char::is_whitespace).unwrap_or((t, ""));
    match key.to_lowercase().as_str() {
        "name" if rest.trim().is_empty() => return Err("the name is missing".into()),
        "name" => return once(&mut d.name, rest.trim().chars().take(200).collect(), "name"),
        "file" => return file(rest, d),
        _ => {}
    }
    let (bare, requirement) = quarter_report::limits::requirement_of(t)?;
    let mut w = Words::of(bare);
    let key = w.next().unwrap_or_default().to_lowercase();
    match key.as_str() {
        "vin" => {
            let (mut lo, mut hi, _, ranged) = w.span(&["V"], "the input voltage")?;
            let mut nominal = if ranged { None } else { Some(lo) };
            if w.is("±") {
                if ranged {
                    return Err("write a range or a tolerance, not both".into());
                }
                let off = tolerance(&mut w, lo)?;
                (lo, hi) = (lo - off, hi + off);
            }
            if w.is("nominal") {
                nominal = Some(w.quantity(&["V"], "the nominal input voltage")?.0);
            }
            w.done()?;
            let nominal = nominal.ok_or("the nominal input is missing: vin 10.8..13.2 V nominal 12 V")?;
            above_zero(lo, "the input voltage")?;
            if !(lo..=hi).contains(&nominal) {
                return Err("the nominal input lies outside the range".into());
            }
            return once(&mut d.vin, (lo, hi, nominal), "vin");
        }
        "vout" => {
            let v = above_zero(w.quantity(&["V"], "the output voltage")?.0, "the output voltage")?;
            if !w.is("±") {
                return Err("the tolerance is missing: vout 3.3 V ±2 %".into());
            }
            let off = tolerance(&mut w, v)?;
            w.done()?;
            return once(&mut d.vout, (v, v - off, v + off), "vout");
        }
        "rated" => {
            let a = above_zero(w.quantity(&["A"], "the rated current")?.0, "the rated current")?;
            w.done()?;
            return once(&mut d.rated, a, "rated");
        }
        "accuracy" => return accuracy(&mut w, d),
        _ => {}
    }
    /// Which side a limit may stand on, so that `efficiency <= 90 %` is a mistake and no limit.
    enum Side { Least, Most, Any }
    let load = |w: &mut Words, what: &str| w.quantity(&["A"], what).map(|q| q.0);
    let limit = |w: &mut Words, units: &[&str], what: &str, side: Side| {
        let b = w.bound(units, what)?;
        match side {
            Side::Least if b.0.is_none() => Err(format!("{what} takes >=, not <=")),
            Side::Most if b.0.is_some() || b.1.is_none() => Err(format!("{what} takes <=")),
            _ => Ok(b),
        }
    };
    let mut at = None;
    let (what, b) = match key.as_str() {
        "efficiency" => {
            let b = limit(&mut w, &["%"], "the efficiency", Side::Least)?;
            if b.0.into_iter().chain(b.1).any(|v| v > 100.) {
                return Err("an efficiency is at most 100 %".into());
            }
            let loads = if w.is("at") {
                Loads::At(above_zero(load(&mut w, "the load")?, "the load")?)
            } else if w.is("from") {
                let a = above_zero(load(&mut w, "the lower load")?, "the lower load")?;
                if !w.is("to") {
                    return Err("write both loads: from 0.5 A to 5 A".into());
                }
                let z = load(&mut w, "the upper load")?;
                if z <= a {
                    return Err("the lower load comes first".into());
                }
                Loads::Over(a, z)
            } else {
                return Err("say at which load: at 2.5 A, or from 0.5 A to 5 A".into());
            };
            let vin = w.is("with").then(|| w.quantity(&["V"], "the input after with").map(|q| q.0)).transpose()?;
            (What::Efficiency { loads, vin }, b)
        }
        "line" | "load" if w.is("regulation") => {
            let b = limit(&mut w, &["%", "V"], &format!("the {key} regulation"), Side::Most)?;
            if key == "line" {
                let at = w.is("at").then(|| load(&mut w, "the load")).transpose()?;
                (What::LineRegulation { load: at }, b)
            } else {
                let from = w.is("from").then(|| load(&mut w, "the smallest load")).transpose()?;
                let vin = w.is("with").then(|| w.quantity(&["V"], "the input after with").map(|q| q.0)).transpose()?;
                (What::LoadRegulation { vin, from }, b)
            }
        }
        "ripple" => (What::Ripple, limit(&mut w, &["V"], "the ripple", Side::Most)?),
        "phase" if w.is("margin") => (What::PhaseMargin, limit(&mut w, &["°"], "the phase margin", Side::Least)?),
        "gain" if w.is("margin") => (What::GainMargin, limit(&mut w, &["dB"], "the gain margin", Side::Least)?),
        "inrush" => (What::Inrush, limit(&mut w, &["A"], "the inrush current", Side::Most)?),
        "soft-start" => (What::SoftStart, limit(&mut w, &["s"], "the soft-start time", Side::Any)?),
        "soft" if w.is("start") => (What::SoftStart, limit(&mut w, &["s"], "the soft-start time", Side::Any)?),
        "start" if w.is("overshoot") => (What::StartOvershoot, limit(&mut w, &["%", "V"], "the overshoot", Side::Most)?),
        "switch" if w.is("rating") => (What::SwitchPeak, (None, Some(above_zero(w.quantity(&["V"], "the rating of the switch")?.0, "the rating")?), "V")),
        "dead" if w.is("time") => {
            let b = limit(&mut w, &["s"], "the dead time", Side::Any)?;
            if w.is("at") {
                at = Some(above_zero(w.quantity(&["V"], "the level of the gates")?.0, "the level of the gates")?);
            }
            (What::DeadTime, b)
        }
        _ => return Err("the line is not understood. A line starts with name, vin, vout, rated, efficiency, line regulation, load regulation, ripple, phase margin, gain margin, inrush, soft-start, start overshoot, switch rating, dead time, accuracy or file".into()),
    };
    let sim = if w.is("sim") { Some(w.next().ok_or("the name of a .meas line is missing after sim")?) } else { None };
    w.done()?;
    d.wants.push(Want { text: t.into(), what, least: b.0, most: b.1, unit: b.2, requirement, sim, at, phase: None });
    Ok(())
}

/// What stands after ±, as volts around `of`.
fn tolerance(w: &mut Words, of: f64) -> Result<f64, String> {
    let (v, u, _) = w.quantity(&["%", "V"], "the tolerance")?;
    let v = if u == "%" { of * v / 100. } else { v };
    if v > 0. && v < of { Ok(v) } else { Err("the tolerance has to be above 0 and under the voltage itself".into()) }
}

fn accuracy(w: &mut Words, d: &mut Draft) -> Result<(), String> {
    const METERS: [(&str, &str); 4] = [("vin", "V"), ("iin", "A"), ("vout", "V"), ("iout", "A")];
    let part = |w: &mut Words, what: &str| w.quantity(&["%"], what).and_then(|q| if q.0 > 0. && q.0 < 50. { Ok(q.0 / 100.) } else { Err(format!("{what} is a percent above 0 and under 50")) });
    let mut any = false;
    while let Some(k) = w.next() {
        any = true;
        let k = k.to_lowercase();
        if k == "scope" {
            let v = part(w, "the accuracy of the scope")?;
            once(&mut d.scope, v, "the accuracy of the scope")?;
            continue;
        }
        let Some(i) = METERS.iter().position(|m| m.0 == k) else { return Err(format!("\"{k}\" has no accuracy here: vin, iin, vout, iout or scope")) };
        let what = format!("the accuracy of {k}");
        let mut a = Accuracy { part: part(w, &what)?, plus: 0. };
        if w.is("+") {
            a.plus = w.quantity(&[METERS[i].1], &what)?.0;
        }
        once(&mut d.meters[i], a, &what)?;
    }
    if any { Ok(()) } else { Err("name what it is of: accuracy vin 0.05 % iin 0.2 % vout 0.05 % iout 0.2 %".into()) }
}

fn file(rest: &str, d: &mut Draft) -> Result<(), String> {
    let mut w = Words::plain(rest)?;
    let kind = w.next().unwrap_or_default().to_lowercase();
    let kind = Kind::ALL.into_iter().find(|k| k.word() == kind).ok_or("say what the file holds: file table, file loop, file start, file ripple, file switch or file simulation, then its name")?;
    let name = w.next().filter(|n| !n.is_empty()).ok_or("the name of the file is missing")?;
    if name.contains(['/', '\\']) || name == ".." || name == "." {
        return Err("name a file that lies in this folder, without a path".into());
    }
    let mut f = File { kind, name, phase: None, bandwidth: None, channel: None, input: None, from: None, vin: None, gates: None, leg: None };
    while let Some(k) = w.next() {
        let k = k.to_lowercase();
        match (kind, k.as_str()) {
            (Kind::Loop, "phase") => {
                let p = if w.is("margin") { Phase::Margin } else if w.is("raw") { Phase::Raw } else { return Err("write phase margin (the instrument shows 180° less the lag) or phase raw (it shows the phase of the loop, with its edge at -180°)".into()) };
                once(&mut f.phase, p, "phase")?;
            }
            (Kind::Ripple, "bandwidth") => {
                let b = if w.is("full") { Bandwidth::Full } else { Bandwidth::Hertz(above_zero(w.quantity(&["Hz"], "the bandwidth")?.0, "the bandwidth")?) };
                once(&mut f.bandwidth, b, "bandwidth")?;
            }
            (Kind::Switch, "node") if w.names_gates() => return Err("node takes one channel, the switch node, and gate the two gate drives. Without a node leave the word out: file switch NAME gate HS LS".into()),
            (Kind::Switch, "phase") => {
                let p = w.next().filter(|p| !p.is_empty()).ok_or("the name of the phase is missing: phase U")?;
                once(&mut f.leg, p, "phase")?;
            }
            (Kind::Start | Kind::Ripple, "output") | (Kind::Switch, "node") => {
                let c = channel(&mut w, &k)?;
                once(&mut f.channel, c, &k)?;
            }
            (Kind::Start | Kind::Switch, "input") => {
                let c = channel(&mut w, &k)?;
                once(&mut f.input, c, &k)?;
            }
            (Kind::Switch, "vin") => {
                let v = above_zero(w.quantity(&["V"], "the input voltage of this capture")?.0, "the input voltage of this capture")?;
                once(&mut f.vin, v, "vin")?;
            }
            (Kind::Start, "from") => {
                let c = channel(&mut w, &k)?;
                once(&mut f.from, c, &k)?;
            }
            (Kind::Switch, "gate") => {
                let high = channel(&mut w, "gate")?;
                let low = channel(&mut w, "the gate of the upper switch").map_err(|_| "name the gate of the upper switch, then that of the lower one: gate HS LS".to_string())?;
                if high.name.eq_ignore_ascii_case(&low.name) {
                    return Err("gate names the same channel twice: the upper switch first, then the lower one, such as gate HS LS".into());
                }
                once(&mut f.gates, (high, low), "gate")?;
            }
            _ => return Err(format!("\"{k}\" is not understood after file {}", kind.word())),
        }
    }
    if kind != Kind::Switch && [&f.channel, &f.input, &f.from].iter().any(|c| c.as_ref().is_some_and(|c| c.probe.is_some())) {
        return Err(format!("a probe setting is read on the file switch line only, not after file {}", kind.word()));
    }
    // The gates turned round are the same phase again, and no channel is of two phases.
    let names = |f: &File| f.gates.iter().flat_map(|(h, l)| [h, l]).chain(&f.channel).map(|c| c.name.clone()).collect::<Vec<_>>();
    let shared = |o: &File, f: &File| {
        let (a, b) = (names(o), names(f));
        o.name.eq_ignore_ascii_case(&f.name) && (a.is_empty() || b.is_empty() || a.iter().any(|x| b.iter().any(|y| crate::bench::same_name(x, y))))
    };
    // A bridge has a capture for each phase. Of anything else, and of a phase, there is one.
    for o in d.files.iter().filter(|o| o.kind == kind) {
        match (&o.leg, &f.leg) {
            (Some(a), Some(b)) if a.eq_ignore_ascii_case(b) => return Err(format!("phase {b} is written twice")),
            (Some(a), Some(b)) if shared(o, &f) => return Err(format!("phase {b} names the same channels of the same file as phase {a}, or one of them. Each phase has two gates of its own")),
            (Some(_), Some(_)) => {}
            _ if kind == Kind::Switch => return Err("file switch is written twice. With a capture for each phase of a bridge, name the phase on each line: file switch u.csv gate HS LS phase U".into()),
            _ => return Err(format!("file {} is written twice", kind.word())),
        }
    }
    d.files.push(f);
    Ok(())
}

fn channel(w: &mut Words, after: &str) -> Result<Channel, String> {
    let name = w.next().filter(|n| !n.is_empty()).ok_or_else(|| format!("the name of a channel is missing after {after}"))?;
    let unit = if w.is("in") {
        let u = w.next().unwrap_or_default();
        Some(match u.as_str() { "V" => "V", "A" => "A", _ => return Err(format!("after in stands V or A, not \"{u}\"")) })
    } else {
        None
    };
    let probe = if w.is("probe") { Some(probe(&w.next().unwrap_or_default())?) } else { None };
    Ok(Channel { name, unit, probe })
}

/// `x10`, `x1` or `10:1`: how much a probe divides.
fn probe(p: &str) -> Result<f64, String> {
    let n = p.strip_prefix(['x', 'X']).or_else(|| p.strip_suffix(":1")).unwrap_or("");
    n.parse::<f64>().ok().filter(|v| v.is_finite() && *v > 0.).ok_or_else(|| format!("after probe stands its setting, such as x10 or x1, not \"{p}\""))
}
