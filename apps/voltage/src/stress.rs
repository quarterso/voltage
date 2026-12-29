//! Ratings: is any part of a drawing over its voltage, current or power in the run that was worked out?
//!
//! What a part can take is written where LTspice has a place for it: `pwr=0.25` of a resistor, `V=16 Irms=1.2` of a
//! capacitor, `Ipk=3` of an inductor. LTspice has none for diodes and transistors, so theirs stand on the sheet as a comment
//! line, as limits do: `* rating M1 Vds=30 Id=5 Pd=1.4`. How much of a rating may be used is `* derate 80`, in percent. None of
//! these changes a result of the simulator.
//!
//! A voltage and a peak current are judged on the highest point of the run. A power, a ripple current and the average current
//! of a diode are means, so they need a run that is at rest or repeats; otherwise they pass only when even the peak is allowed.
//! The current of a diode counts in both directions: a Zener diode does its work with the current the wrong way round.
//! What has no rating, or cannot be decided, is Not checked with the reason.

use quarter_report::limits::{Answer as Held, hold};
use quarter_schematic::{Item, Nets, Placed, Sheet, nets, symbol};
use quarter_spice::{Plot, Series, parse_number, step};

use crate::desk::write_below;
use crate::measure::measure;
use crate::spread::{percent_text, said, set_pair, without_pair};
use crate::work::{Answer, plain_name};

/// How much of a rating is used at most when the drawing does not say.
pub const DERATE: f64 = 0.8;

/// How a number is taken from the run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum How {
    /// The highest point, of either sign.
    Peak,
    /// The highest point from the second pin to the first: a diode the wrong way round.
    Reverse,
    Mean,
    Rms,
}

/// Of what the number is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Of {
    /// Between the first pin and the last.
    Volts,
    /// Into the first pin.
    Amps,
    Watts,
}

/// One thing that a part is rated for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rating {
    /// The key as it is written into the drawing.
    pub key: &'static str,
    /// What the box beside the sheet is called: "Rated voltage".
    pub label: &'static str,
    /// What the table calls it: "Voltage".
    pub what: &'static str,
    pub unit: &'static str,
    of: Of,
    how: How,
}

const fn rating(key: &'static str, label: &'static str, what: &'static str, unit: &'static str, of: Of, how: How) -> Rating {
    Rating { key, label, what, unit, of, how }
}

const RESISTOR: &[Rating] = &[rating("pwr", "Rated power", "Power", "W", Of::Watts, How::Mean)];
const CAPACITOR: &[Rating] = &[rating("V", "Rated voltage", "Voltage", "V", Of::Volts, How::Peak), rating("Irms", "Rated ripple current", "Ripple current, RMS", "A", Of::Amps, How::Rms)];
const INDUCTOR: &[Rating] = &[rating("Ipk", "Rated peak current", "Peak current", "A", Of::Amps, How::Peak)];
const DIODE: &[Rating] = &[rating("Vr", "Rated reverse voltage", "Reverse voltage", "V", Of::Volts, How::Reverse), rating("If", "Rated average current", "Average current", "A", Of::Amps, How::Mean)];
const FET: &[Rating] = &[rating("Vds", "Rated VDS", "VDS", "V", Of::Volts, How::Peak), rating("Id", "Rated ID", "Drain current, peak", "A", Of::Amps, How::Peak), rating("Pd", "Rated power", "Power", "W", Of::Watts, How::Mean)];
const BIPOLAR: &[Rating] = &[rating("Vce", "Rated VCE", "VCE", "V", Of::Volts, How::Peak), rating("Ic", "Rated IC", "Collector current, peak", "A", Of::Amps, How::Peak), rating("Pd", "Rated power", "Power", "W", Of::Watts, How::Mean)];

/// The letter that the simulator reads a part by.
fn letter(p: &Placed) -> char {
    let own = p.get("Prefix").chars().next().filter(char::is_ascii_alphabetic);
    own.or_else(|| symbol(&p.symbol).and_then(|s| s.prefix.chars().next())).unwrap_or(' ').to_ascii_uppercase()
}

/// What a part can be rated for. Empty for sources, subcircuits and what Voltage does not know.
pub fn ratings_of(p: &Placed) -> &'static [Rating] {
    match letter(p) {
        'R' => RESISTOR,
        'C' => CAPACITOR,
        'L' => INDUCTOR,
        'D' => DIODE,
        'M' | 'J' => FET,
        'Q' => BIPOLAR,
        _ => &[],
    }
}

/// Whether the ratings of a part stand in its own lines, as LTspice has them, and not in a comment line of the sheet.
fn in_its_lines(p: &Placed) -> bool {
    matches!(letter(p), 'R' | 'C' | 'L')
}

/// Takes the ratings out of the lines of a part: what is left is what the simulator works with.
pub(crate) fn bare_of_ratings(p: &mut Placed) {
    if in_its_lines(p) {
        for r in ratings_of(p) {
            set_pair(p, r.key, "");
        }
    }
}

/// The value of `key=value` in some words. Capitals and spaces around the sign do not count. Two that differ leave open which
/// one is meant, and come back as both, which is no number.
fn pair(text: &str, key: &str) -> Option<String> {
    let text = text.replace('=', " = ");
    let w: Vec<&str> = text.split_whitespace().collect();
    let mut all: Vec<&str> = (0..w.len()).filter(|i| w[*i].eq_ignore_ascii_case(key) && w.get(*i + 1) == Some(&"=")).map(|i| w.get(i + 2).copied().unwrap_or_default()).collect();
    all.dedup();
    (!all.is_empty()).then(|| all.join(" and "))
}

/// The words after `* WORD` of a comment line, such as "M1 Vds=30" of `* rating M1 Vds=30`.
fn comment<'a>(line: &'a str, word: &str) -> Option<&'a str> {
    let rest = line.trim().strip_prefix('*')?.trim_start();
    let head = rest.get(..word.len()).filter(|h| h.eq_ignore_ascii_case(word))?;
    let rest = &rest[head.len()..];
    (rest.is_empty() || rest.starts_with(char::is_whitespace)).then(|| rest.trim())
}

/// Every command line of the sheet: the item it is in, its place there, and the line.
fn lines(s: &Sheet) -> impl Iterator<Item = (usize, usize, &str)> {
    s.items.iter().enumerate().filter_map(|(i, x)| if let Item::Text { text, command: true, .. } = x { Some((i, text)) } else { None }).flat_map(|(i, text)| text.lines().enumerate().map(move |(k, l)| (i, k, l)))
}

/// The comment lines with the ratings of a part: the item, its place there, and its pairs. There is one, unless somebody wrote
/// a second by hand.
fn lines_of<'a>(s: &'a Sheet, name: &str) -> Vec<(usize, usize, &'a str)> {
    lines(s).filter_map(|(i, k, l)| {
        let rest = comment(l, "rating")?;
        let first = rest.split_whitespace().next()?;
        first.eq_ignore_ascii_case(name).then(|| (i, k, rest[first.len()..].trim()))
    }).collect()
}

/// A rating as it is written in the drawing. Empty when it has none.
pub fn rating_text(s: &Sheet, part: usize, r: &Rating) -> String {
    let Some(Item::Part(p)) = s.items.get(part) else { return String::new() };
    let text = if in_its_lines(p) { pair(&said(p), r.key) } else { pair(&lines_of(s, p.name()).iter().map(|l| l.2).collect::<Vec<_>>().join(" "), r.key) };
    // LTspice writes 0 for what nobody filled in.
    text.filter(|t| parse_number(t) != Some(0.)).unwrap_or_default()
}

/// A rating as a person types it: a number over 0, such as 16, 0.25 or 250m. None for anything else.
pub fn number(text: &str) -> Option<f64> {
    parse_number(text.trim()).filter(|v| v.is_finite() && *v > 0.)
}

/// Replaces line `k` of a text on the sheet, or takes it out with None. A text that is left empty goes when no part comes after
/// it: what the simulator said of a part is known by the place of the part in the items, and that must not move.
fn put_line(s: &mut Sheet, i: usize, k: usize, line: Option<String>) {
    let last = !s.items.iter().skip(i + 1).any(|x| matches!(x, Item::Part(_)));
    let Some(Item::Text { text, .. }) = s.items.get_mut(i) else { return };
    let mut all: Vec<String> = text.lines().map(String::from).collect();
    match line {
        Some(l) => all[k] = l,
        None if all.len() > 1 => _ = all.remove(k),
        None if last => {
            s.items.remove(i);
            return;
        }
        // A bare "* rating M1" says nothing and does no harm.
        None => return,
    }
    *text = all.join("\n");
}

/// Writes a rating into the drawing, or takes it out with an empty text. Nothing else that the drawing says is changed, every
/// part keeps its place in the items, and the simulator gives the same answer. With two lines for one part the rating is taken
/// out of both and written into the first, so that it says one thing.
pub fn set_rating(s: &mut Sheet, part: usize, r: &Rating, text: &str) {
    let text = text.split_whitespace().collect::<String>();
    let Some(Item::Part(p)) = s.items.get_mut(part) else { return };
    let name = p.name().to_string();
    if in_its_lines(p) {
        return set_pair(p, r.key, &text);
    }
    let low = r.key.to_ascii_lowercase();
    let found: Vec<(usize, usize, String)> = lines_of(s, &name).into_iter().map(|(i, k, rest)| (i, k, rest.to_string())).collect();
    if found.is_empty() && !text.is_empty() {
        return add_line(s, &format!("* rating {name} {}={text}", r.key));
    }
    // From the last one: a line that goes moves those behind it.
    for (n, (i, k, was)) in found.into_iter().enumerate().rev() {
        let mut rest = was.clone();
        while let Some(less) = without_pair(&rest, &low) {
            rest = less;
        }
        if n == 0 && !text.is_empty() {
            rest = format!("{rest} {}={text}", r.key).trim().to_string();
        }
        if rest == was {
            continue;
        }
        // What cannot go loses its pairs all the same.
        put_line(s, i, k, Some(format!("* rating {name} {rest}").trim_end().to_string()));
        if rest.is_empty() {
            put_line(s, i, k, None);
        }
    }
}

/// Adds a comment line: to a text that has ratings already, or below the drawing.
fn add_line(s: &mut Sheet, line: &str) {
    let home = lines(s).find(|l| comment(l.2, "rating").is_some() || comment(l.2, "derate").is_some()).map(|l| l.0);
    if let Some(i) = home {
        if let Item::Text { text, .. } = &mut s.items[i] {
            *text = format!("{text}\n{line}");
            return;
        }
    }
    write_below(s, line);
}

/// The ratings of a transistor or a diode go with it when it gets another name.
pub fn renamed(s: &mut Sheet, from: &str, to: &str) {
    let all: Vec<(usize, usize, String)> = lines_of(s, from).into_iter().map(|(i, k, rest)| (i, k, format!("* rating {to} {rest}").trim_end().to_string())).collect();
    for (i, k, line) in all {
        put_line(s, i, k, Some(line));
    }
}

/// How much of a rating may be used, as a part of one: what `* derate 80` says, or [`DERATE`]. An error is a line that is no
/// percentage.
pub fn derate(s: &Sheet) -> Result<f64, String> {
    let mut all: Vec<&str> = lines(s).filter_map(|l| comment(l.2, "derate")).collect();
    all.dedup();
    if all.is_empty() {
        return Ok(DERATE);
    }
    let text = all.join(" and ");
    share(&text).ok_or_else(|| format!("\"* derate {text}\" is no percentage over 0 and up to 100, such as * derate 80"))
}

/// "80" and "80 %" are 0.8.
pub fn share(text: &str) -> Option<f64> {
    text.trim().trim_end_matches('%').trim_end().parse::<f64>().ok().filter(|v| *v > 0. && *v <= 100.).map(|v| v / 100.)
}

/// Writes how much of a rating may be used, in percent. Where the drawing says it twice, both lines say the same then.
pub fn set_derate(s: &mut Sheet, text: &str) {
    let line = format!("* derate {}", text.trim().trim_end_matches('%').trim_end());
    let found: Vec<(usize, usize)> = lines(s).filter(|l| comment(l.2, "derate").is_some()).map(|l| (l.0, l.1)).collect();
    if found.is_empty() {
        return add_line(s, &line);
    }
    for (i, k) in found {
        put_line(s, i, k, Some(line.clone()));
    }
}

/// Where in the run a number is from.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum When {
    Rest,
    /// The place on the axis, and its unit.
    At(f64, &'static str),
    /// The mean, or the RMS, of a run that repeats or does not move any more.
    Mean,
    Rms,
    /// What it is once nothing moves any more.
    Settled,
}

impl When {
    pub fn words(&self) -> String {
        match self {
            When::Rest => "at rest".into(),
            When::At(x, unit) => format!("at {}", quarter_report::text(*x, unit)),
            When::Mean => "mean of a period".into(),
            When::Rms => "RMS of a period".into(),
            When::Settled => "once it has settled".into(),
        }
    }
}

/// One rating of one part, held against the run.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    /// Its place in the items of the sheet.
    pub part: usize,
    pub name: String,
    /// "Voltage". Empty for a part that Voltage has no ratings for.
    pub what: &'static str,
    pub unit: &'static str,
    pub value: Option<f64>,
    pub when: Option<When>,
    /// The run of a `.step` that is worst for it.
    pub step: Option<String>,
    pub rated: Option<f64>,
    pub answer: Held,
    /// The curves that show it: its current, and for a voltage those of its wires.
    pub curves: Vec<String>,
}

impl Row {
    /// How much of the rating is used, as a part of one.
    pub fn used(&self) -> Option<f64> {
        Some(self.value? / self.rated?)
    }

    /// Where the cursor of the curves goes to show it.
    pub fn at(&self) -> Option<f64> {
        match self.when { Some(When::At(x, _)) => Some(x), _ => None }
    }

    /// Why it is as it is: "about 93 % of 10.0 V, and you allow 80 %".
    pub fn why(&self, derate: f64) -> String {
        match (&self.answer, self.used(), self.rated) {
            (Held::NotChecked(why), ..) => why.clone(),
            (a, Some(u), Some(r)) => {
                let (allow, mut used) = (percent_text(derate), percent(u));
                if *a == Held::Crossed && used == allow {
                    // 80.3 % is over 80 %, and says so.
                    used = format!("{:.2} %", u * 100.);
                }
                format!("about {used} of {}, and you allow {allow}", quarter_report::exact(r, self.unit))
            }
            _ => String::new(),
        }
    }
}

/// "93 %", and "0.4 %" for less than ten.
pub fn percent(part: f64) -> String {
    let v = part * 100.;
    if v.abs() < 9.95 { format!("{} %", format!("{v:.1}").trim_end_matches('0').trim_end_matches('.')) } else { format!("{v:.0} %") }
}

/// Every part with what it takes in the run.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Table {
    /// Failures first, then what was not checked, then the one that uses the most of its rating.
    pub rows: Vec<Row>,
    pub derate: f64,
    /// Lines with ratings that name no part, or say nothing that is read, and parts that are in no row.
    pub notes: Vec<String>,
    /// Why nothing at all is held, such as a run over frequency.
    pub blocked: Option<String>,
}

impl Table {
    pub fn failed(&self) -> usize {
        self.rows.iter().filter(|r| r.answer == Held::Crossed).count()
    }

    /// The first line. It never says that all hold while something is not checked.
    pub fn headline(&self) -> String {
        if self.rows.is_empty() {
            return "No part of this drawing has a rating that Voltage can hold.".into();
        }
        if let Some(why) = &self.blocked {
            return format!("Not checked. {why}");
        }
        let names = |f: &dyn Fn(&Row) -> bool| {
            let mut all: Vec<(usize, &str)> = vec![];
            for r in self.rows.iter().filter(|r| f(*r)) {
                if !all.iter().any(|a| a.0 == r.part) {
                    all.push((r.part, r.name.as_str()));
                }
            }
            all
        };
        let rated = names(&|r: &Row| r.rated.is_some());
        let bare = names(&|r: &Row| r.rated.is_none()).into_iter().filter(|b| !rated.contains(b)).count();
        let open = self.rows.iter().filter(|r| matches!(r.answer, Held::NotChecked(_)) && rated.iter().any(|x| x.0 == r.part)).count();
        let over = names(&|r: &Row| r.answer == Held::Crossed);
        // With nothing held there is no "no part is over" to say.
        if over.is_empty() && !self.rows.iter().any(|r| r.answer == Held::Held) {
            return if rated.is_empty() { "Nothing is checked: no part has a rating yet.".into() } else { "Nothing is checked: no rating could be held against this run.".into() };
        }
        let mut t = match over.as_slice() {
            [] if bare == 0 && open == 0 => format!("No part is over {} of a rating.", percent_text(self.derate)),
            [] => "No part is over a rating.".into(),
            [one] => format!("{} is over what you allow.", one.1),
            many => format!("{} parts are over what you allow: {}.", many.len(), many.iter().take(6).map(|m| m.1).collect::<Vec<_>>().join(", ") + if many.len() > 6 { " and more" } else { "" }),
        };
        match bare {
            0 => {}
            1 => t += " 1 part has no rating, so it is not checked.",
            n => t += &format!(" {n} parts have no rating, so they are not checked."),
        }
        match open {
            0 => {}
            1 => t += " 1 more check was not made.",
            n => t += &format!(" {n} more checks were not made."),
        }
        t
    }
}

/// What a run gives for one rating.
struct Found {
    value: f64,
    when: When,
    /// How far the value may be off.
    doubt: f64,
    /// It is the number that is rated, and not only a peak that the number is under.
    sure: bool,
    /// For a number that is taken after the start of the run: the same over the whole of it, start included.
    whole: Option<f64>,
    /// The most volts that a polarised capacitor has the wrong way round, when it has any.
    wrong_way: Option<f64>,
}

/// One run: its curves by name without the step, and whether each of its points is a circuit at rest.
struct Run<'a> {
    step: Option<String>,
    plot: &'a Plot,
    still: bool,
    curves: Vec<(&'a str, &'a Series)>,
    /// One point of it only: a step at rest.
    point: Option<usize>,
}

impl Run<'_> {
    fn get(&self, name: &str) -> Option<Vec<f64>> {
        let s = self.curves.iter().find(|c| c.0.eq_ignore_ascii_case(name))?.1;
        Some(match self.point { Some(i) => vec![*s.values.get(i)?], None => s.values.clone() })
    }

    fn x(&self) -> &[f64] {
        match self.point { Some(i) => self.plot.x.get(i..=i).unwrap_or_default(), None => &self.plot.x }
    }
}

/// The name of a curve without the step that it is of.
fn bare(name: &str) -> &str {
    name.split(" [").next().unwrap_or(name)
}

/// The runs that ratings are held against: in time and over a source, every step by itself, or else the circuit at rest.
fn runs(a: &Answer) -> Result<Vec<Run<'_>>, String> {
    let mut out: Vec<Run> = vec![];
    for p in a.plots.iter().filter(|p| matches!(p.title, "Transient" | "DC sweep")) {
        for (name, own, s) in a.curves_of(p) {
            let step = name.split_once(" [").map(|n| n.1.trim_end_matches(']').to_string());
            let at = out.iter().position(|r| r.step == step && std::ptr::eq(r.plot, own)).unwrap_or_else(|| {
                out.push(Run { step, plot: own, still: p.title == "DC sweep", curves: vec![], point: None });
                out.len() - 1
            });
            out[at].curves.push((bare(&s.name), s));
        }
        if p.series.is_empty() {
            return Err("The runs of the .step could not be put together, so nothing of them is held.".into());
        }
    }
    if !out.is_empty() {
        return Ok(out);
    }
    if a.plots.iter().any(|p| p.x.len() > 1 && p.title != "Steps at rest") {
        return Err("This run is over frequency and has no volts and amperes in time. Work the drawing out at rest or in time.".into());
    }
    let of = |p: &'_ Plot| -> Vec<(usize, Option<String>)> {
        if p.title != "Steps at rest" {
            return vec![(0, None)];
        }
        // The axis is the first thing that is stepped. With a second, the run is said by its number too.
        let more = p.curve < p.x.len();
        p.x.iter().enumerate().map(|(i, x)| {
            let label = step::label(&[(step::What::Param(p.axis.clone()), *x)]);
            (i, Some(if more { format!("{label}, run {} of {}", i + 1, p.x.len()) } else { label }))
        }).collect()
    };
    let Some(p) = a.plots.iter().find(|p| p.title == "Steps at rest").or_else(|| a.plots.iter().find(|p| p.title == "Operating point")) else { return Err("The drawing was not worked out.".into()) };
    Ok(of(p).into_iter().map(|(i, step)| Run { step, plot: p, still: true, curves: p.series.iter().map(|s| (s.name.as_str(), s)).collect(), point: Some(i) }).collect())
}

/// How far the mean of one period may be from that of a period half the way back, as a part of it, for a run that has settled.
const SETTLED: f64 = 0.01;

/// The mean of a curve in time, or the root of the mean of its squares, between two places. A straight line between points.
fn mean(x: &[f64], y: &[f64], from: f64, to: f64, squares: bool) -> Option<f64> {
    let mut area = 0.;
    for k in 1..x.len().min(y.len()) {
        let (lo, hi) = (x[k - 1].max(from), x[k].min(to));
        if hi <= lo {
            continue;
        }
        let at = |t: f64| y[k - 1] + (y[k] - y[k - 1]) * (t - x[k - 1]) / (x[k] - x[k - 1]);
        let (a, b) = (at(lo), at(hi));
        area += (hi - lo) * if squares { (a * a + a * b + b * b) / 3. } else { (a + b) / 2. };
    }
    let m = area / (to - from);
    (to > from && m.is_finite()).then(|| if squares { m.max(0.).sqrt() } else { m })
}

/// The mean or the RMS of a run in time that has settled: it does not move any more, or it repeats and its last period is as
/// one half the way back. With it comes how far these two are apart, and whether it stands still and does not repeat. None for a
/// run that is still on its way.
fn settled(x: &[f64], y: &[f64], squares: bool) -> Option<(f64, f64, bool)> {
    let (first, last) = (*x.first()?, *x.last()?);
    let span = last - first;
    if span.is_nan() || span <= 0. || y.iter().any(|v| !v.is_finite()) {
        return None;
    }
    let peak = y.iter().fold(0f64, |a, v| a.max(v.abs()));
    if peak == 0. {
        return Some((0., 0., true));
    }
    let close = |a: f64, b: f64| (a - b).abs() <= SETTLED * a.abs().max(b.abs());
    // The first cycles of a supply that starts are no measure of the later ones, so the run is also looked at from later on.
    for part in [0., 0.5, 0.75] {
        let from = first + part * span;
        let Some(m) = measure(x, y, from, f64::INFINITY) else { continue };
        let Some(f) = m.frequency.filter(|_| m.periods >= 2) else { continue };
        let (t, n) = (1. / f, m.periods);
        let begin = m.whole_from.unwrap_or(from);
        let of = |k: usize| mean(x, y, begin + k as f64 * t, begin + (k + 1) as f64 * t, squares);
        if let (Some(end), Some(mid), Some(before)) = (of(n - 1), of((n - 1) / 2), of(n - 2)) {
            // A mean that is nearly nothing beside the peak is nothing: the charge that goes in and out of a capacitor.
            let nothing = end.abs().max(mid.abs()) < 1e-3 * peak;
            if nothing || close(end, mid) && close(end, before) {
                return Some((end, (end - mid).abs().max((end - before).abs()), false));
            }
        }
    }
    // It stands still over the second half.
    let half = x.partition_point(|t| *t < first + 0.5 * span);
    let (lo, hi) = y.get(half..)?.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| (a.min(*v), b.max(*v)));
    let most = lo.abs().max(hi.abs());
    (hi - lo <= SETTLED * most || most < 1e-6 * peak).then(|| (if squares { most } else { hi }, hi - lo, true))
}

fn find(run: &Run, r: &Rating, volts: &[f64], amps: &[f64], watts: &[f64]) -> Option<Found> {
    let y: Vec<f64> = match (r.of, r.how) {
        (Of::Volts, How::Reverse) => volts.iter().map(|v| (-v).max(0.)).collect(),
        (Of::Volts, _) => volts.iter().map(|v| v.abs()).collect(),
        // Also for the average current of a diode: that of a Zener diode goes the other way and heats it the same.
        (Of::Amps, _) => amps.iter().map(|v| v.abs()).collect(),
        (Of::Watts, _) => watts.to_vec(),
    };
    let x = run.x();
    if y.is_empty() || y.len() != x.len() || y.iter().any(|v| !v.is_finite()) {
        return None;
    }
    // The first of the highest.
    let top = (0..y.len()).min_by(|a, b| y[*b].total_cmp(&y[*a]))?;
    let peak = Found { value: y[top], when: if run.point.is_some() { When::Rest } else { When::At(x[top], run.plot.axis_unit) }, doubt: 0., sure: true, whole: None, wrong_way: None };
    if run.still || matches!(r.how, How::Peak | How::Reverse) {
        return Some(peak);
    }
    // The RMS of the current itself: the size of one that goes both ways has twice as many periods, and the same RMS.
    let squares = r.how == How::Rms;
    let of = if squares { amps } else { &y[..] };
    Some(match settled(x, of, squares) {
        Some((value, doubt, still)) => {
            let when = if still { When::Settled } else if squares { When::Rms } else { When::Mean };
            Found { value, when, doubt, sure: true, whole: mean(x, of, x[0], x[x.len() - 1], squares), wrong_way: None }
        }
        None => Found { sure: false, ..peak },
    })
}

/// Holds every rating of a drawing against its answer. It goes over every point of every run, so it is not for the thread of
/// a window.
pub fn table(s: &Sheet, a: &Answer) -> Table {
    let all = nets(s);
    let (allow, bad) = match derate(s) { Ok(d) => (d, None), Err(e) => (DERATE, Some(e)) };
    let runs = if a.plots.is_empty() && a.faults.is_empty() { Err("The drawing was not worked out.".into()) } else if let Some(f) = a.faults.first() { Err(format!("The drawing was not worked out: {}", f.text)) } else { runs(a) };
    let unused = a.unused.as_ref().map(|u| format!("{u}. It could change the result."));
    let blocked = runs.as_ref().err().cloned().or(unused).or_else(|| bad.map(|b| format!("{b}.")));
    let mut out = Table { rows: vec![], derate: allow, notes: vec![], blocked: blocked.clone() };
    for (i, p) in s.parts() {
        let which = ratings_of(p);
        if which.is_empty() {
            let why = match letter(p) {
                'V' | 'I' | 'E' | 'F' | 'G' | 'H' | 'B' => continue,
                'X' => "Voltage does not know the current and the power of a subcircuit or an op amp. Look in its data sheet.",
                _ => "Voltage has no ratings for this kind of part.",
            };
            out.rows.push(Row { part: i, name: p.name().into(), what: "", unit: "", value: None, when: None, step: None, rated: None, answer: Held::NotChecked(why.into()), curves: vec![] });
            continue;
        }
        let found: Vec<(&Run, Option<Vec<Option<Found>>>)> = match &runs {
            Ok(r) => r.iter().map(|r| (r, taken(r, p, &all, which))).collect(),
            Err(_) => vec![],
        };
        for (k, r) in which.iter().enumerate() {
            let text = rating_text(s, i, r);
            let rated = if text.is_empty() { None } else { Some(number(&text).ok_or_else(|| format!("Its rating \"{text}\" is no number over 0."))) };
            let mut row = Row { part: i, name: p.name().into(), what: r.what, unit: r.unit, value: None, when: None, step: None, rated: rated.as_ref().and_then(|r| r.clone().ok()), answer: Held::NotChecked(String::new()), curves: curves(p, r, &all) };
            let mut worst: Option<Row> = None;
            for (run, got) in &found {
                let mut one = row.clone();
                one.step.clone_from(&run.step);
                match got.as_ref().and_then(|g| g[k].as_ref()) {
                    None => one.answer = Held::NotChecked("There is no voltage or current of it in this run.".into()),
                    Some(f) => {
                        (one.value, one.when) = (Some(f.value), Some(f.when));
                        one.answer = held(f, &rated, r, allow, a);
                    }
                }
                let before = |w: &Row| crate::sim_check::rank(&one.answer).cmp(&crate::sim_check::rank(&w.answer)).then(w.value.unwrap_or(f64::INFINITY).total_cmp(&one.value.unwrap_or(f64::INFINITY))).is_lt();
                if worst.as_ref().is_none_or(before) {
                    worst = Some(one);
                }
            }
            if let Some(w) = worst {
                row = w;
            }
            if let Some(why) = &blocked {
                row.answer = Held::NotChecked(why.clone());
            }
            out.rows.push(row);
        }
    }
    out.notes.extend(unread(s));
    let in_text = lines(s).filter(|l| l.2.starts_with(|c: char| c.is_ascii_alphabetic() && !c.eq_ignore_ascii_case(&'k'))).count();
    if in_text > 0 {
        out.notes.push("Parts that are written in a command are not in this table.".into());
    }
    // Stable: the parts keep the order of the drawing inside each group.
    out.rows.sort_by(|x, y| crate::sim_check::rank(&x.answer).cmp(&crate::sim_check::rank(&y.answer)).then(y.rated.is_some().cmp(&x.rated.is_some())).then(y.used().unwrap_or(-1.).total_cmp(&x.used().unwrap_or(-1.))));
    out
}

fn held(f: &Found, rated: &Option<Result<f64, String>>, r: &Rating, allow: f64, a: &Answer) -> Held {
    let rated = match rated {
        None => return Held::NotChecked(format!("No {} is given.", r.label.to_lowercase().replace("vds", "VDS").replace("vce", "VCE").replace("rated id", "rated ID").replace("rated ic", "rated IC"))),
        Some(Err(why)) => return Held::NotChecked(why.clone()),
        Some(Ok(v)) => *v,
    };
    let most = allow * rated;
    let doubt = f.doubt + a.slack(f.value);
    if f.sure {
        let why = if a.rough.is_some() { a.slack_why() } else { "The run has not quite settled.".into() };
        let answer = hold(f.value, doubt, None, Some(most), &why);
        if answer != Held::Held {
            return answer;
        }
        if let Some(v) = f.wrong_way {
            return Held::NotChecked(format!("It is a polarised capacitor and has {} the wrong way round in this run.", quarter_report::text(v, "V")));
        }
        // It holds once it has settled. A start that takes more is for the pulse rating of the data sheet.
        if let Some(w) = f.whole.filter(|w| *w > most) {
            return Held::NotChecked(format!("Once settled it is under the rating, but over the whole run, with its start, it is {}. Hold the start against the pulse rating in the data sheet, or start the run later.", quarter_report::text(w, r.unit)));
        }
        return answer;
    }
    // Only the peak is known. What it stands for is under it.
    if f.value + doubt <= most {
        return Held::Held;
    }
    Held::NotChecked(format!("The run does not settle into a repeating state, so {} is not known. Its peak alone is {}. Run it for longer.", if r.how == How::Rms { "its RMS" } else { "its mean" }, quarter_report::text(f.value, r.unit)))
}

/// What a part takes in a run, for each of its ratings. None when a voltage or its current is not there.
fn taken(run: &Run, p: &Placed, all: &Nets, which: &[Rating]) -> Option<Vec<Option<Found>>> {
    let n = run.x().len();
    let volt = |k: usize| -> Option<Vec<f64>> {
        let net = all.at(*p.pins().get(k)?)?;
        if net.name == "0" { Some(vec![0.; n]) } else { run.get(&format!("V({})", net.name)) }
    };
    let amp = |word: &str| -> Option<Vec<f64>> {
        let name = run.curves.iter().find(|c| c.0.split_once('(').is_some_and(|(w, rest)| w.eq_ignore_ascii_case(word) && plain_name(rest.trim_end_matches(')')).eq_ignore_ascii_case(p.name())))?.0;
        run.get(name)
    };
    let minus = |a: &[f64], b: &[f64]| -> Vec<f64> { a.iter().zip(b).map(|(a, b)| a - b).collect() };
    let (volts, amps, watts) = match letter(p) {
        'M' | 'J' | 'Q' => {
            // Drain, gate and source, or collector, base and emitter. The heat is made by the current of both ways in.
            let (d, g, s) = (volt(0)?, volt(1)?, volt(2)?);
            let words = if letter(p) == 'Q' { ["Ic", "Ib"] } else { ["Id", "Ig"] };
            let (id, ig) = (amp(words[0])?, amp(words[1])?);
            let (vds, vgs) = (minus(&d, &s), minus(&g, &s));
            let watts = (0..vds.len().min(id.len()).min(ig.len()).min(vgs.len())).map(|i| vds[i] * id[i] + vgs[i] * ig[i]).collect::<Vec<f64>>();
            (vds, id, watts)
        }
        _ => {
            let (v, i) = (minus(&volt(0)?, &volt(1)?), amp("I")?);
            let watts = v.iter().zip(&i).map(|(v, i)| v * i).collect();
            (v, i, watts)
        }
    };
    // LTspice's polarised capacitor has its plus at the first pin.
    let polar = p.symbol.rsplit(['\\', '/']).next().is_some_and(|n| n.eq_ignore_ascii_case("polcap"));
    let wrong = if polar { Some(volts.iter().fold(0f64, |a, v| a.max(-v))).filter(|v| *v > 0.1) } else { None };
    Some(which.iter().map(|r| find(run, r, &volts, &amps, &watts).map(|f| Found { wrong_way: wrong.filter(|_| r.of == Of::Volts), ..f })).collect())
}

/// The curves that show a rating: the current of the part, and for a voltage the wires it is between.
fn curves(p: &Placed, r: &Rating, all: &Nets) -> Vec<String> {
    let word = match letter(p) { 'M' | 'J' => "Id", 'Q' => "Ic", _ => "I" };
    let mut out = vec![format!("{word}({})", p.name())];
    if r.of == Of::Volts {
        let pins = p.pins();
        let ends = [pins.first(), if pins.len() == 2 { pins.get(1) } else { pins.get(2) }];
        out.extend(ends.into_iter().flatten().filter_map(|q| all.at(*q)).filter(|n| n.name != "0").map(|n| format!("V({})", n.name)));
    }
    out
}

/// The `* rating` lines that nothing is read from.
fn unread(s: &Sheet) -> Vec<String> {
    let mut out = vec![];
    for (_, _, l) in lines(s) {
        let Some(rest) = comment(l, "rating") else { continue };
        let name = rest.split_whitespace().next().unwrap_or_default();
        let part = s.parts().find(|(_, p)| p.name().eq_ignore_ascii_case(name)).map(|(_, p)| p);
        let Some(p) = part else {
            out.push(format!("The line \"{}\" names no part of this drawing.", l.trim()));
            continue;
        };
        if in_its_lines(p) {
            out.push(format!("The line \"{}\" is not read: the ratings of {name} belong into its own line, such as {}.", l.trim(), ratings_of(p).iter().map(|r| format!("{}=", r.key)).collect::<Vec<_>>().join(" ")));
            continue;
        }
        let pairs = rest[name.len()..].replace('=', " = ");
        let w: Vec<&str> = pairs.split_whitespace().collect();
        for (i, k) in w.iter().enumerate().filter(|(i, _)| w.get(i + 1) == Some(&"=")) {
            if !ratings_of(p).iter().any(|r| r.key.eq_ignore_ascii_case(k)) {
                out.push(format!("{k}={} in the ratings of {name} is not read.", w.get(i + 2).copied().unwrap_or_default()));
            }
        }
    }
    out
}
