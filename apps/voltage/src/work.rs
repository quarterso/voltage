//! From a drawing to its answers, with everything that is wrong or doubtful pointed at its place on the sheet.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

pub(crate) use quarter_engine::reach::near;
use quarter_schematic::{LIBRARY_HEAD, Point, Sheet, netlist_with, nets, ours};
use quarter_spice::{Analysis, Circuit, Fault, Plot, doubts, meas, run_noted, step};

/// Something to tell the person, and where on the sheet it is.
#[derive(Debug, Clone, PartialEq)]
pub struct Said {
    pub text: String,
    pub at: Option<Point>,
    /// The part it is about, by its place in the items.
    pub part: Option<usize>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Answer {
    /// The point of rest first, then what the drawing asks for.
    pub plots: Vec<Plot>,
    pub faults: Vec<Said>,
    pub doubts: Vec<Said>,
    /// Which files, models, subcircuits and functions the run used, one line each place, in words.
    pub models: Vec<String>,
    pub netlist: String,
    /// What the `.meas` lines gave, one row for each and each step.
    pub meas: Vec<MeasRow>,
    /// The doubt of a run that took an answer before it had come to rest: its values are good to 0.1 % and 1 uV and no
    /// finer. Whatever holds a value against a limit asks [`Answer::slack`] first.
    pub rough: Option<String>,
    /// The note of a value that was given, not used, and could change the result. No limit is held against such a run.
    pub unused: Option<String>,
    /// The curves of each run of a `.step` on its own points, by the label of the run, when the runs took other points and
    /// `plots` has them on shared ones. What is drawn, measured or held is these: see [`Answer::curves_of`].
    pub runs: Vec<(String, Plot)>,
    /// Every file that the run read beside the drawing, such as its models: where it is, and the SHA-256 of what was read.
    pub files: Vec<(PathBuf, String)>,
}

impl Answer {
    /// Every curve of a plot by its name, with the plot whose points it was worked out at. With `.step` that is the run's own
    /// plot and not the points that all runs share.
    pub fn curves_of<'a>(&'a self, p: &'a Plot) -> Vec<(String, &'a Plot, &'a quarter_spice::Series)> {
        // No curves in the plot: the runs could not be put together, and the reason stands with the doubts.
        // Of two plots with one title the runs are of the last.
        let last = self.plots.iter().rfind(|q| q.title == p.title).is_some_and(|q| std::ptr::eq(q, p));
        if p.series.is_empty() || !last || !self.runs.iter().any(|r| r.1.title == p.title) {
            return p.series.iter().map(|s| (s.name.clone(), p, s)).collect();
        }
        self.runs.iter().filter(|r| r.1.title == p.title).flat_map(|(label, own)| own.series.iter().filter(|s| !s.inner).map(move |s| (format!("{} [{label}]", s.name), own, s))).collect()
    }

    /// One curve of a plot by its name, with the plot whose points it was worked out at.
    pub fn curve<'a>(&'a self, p: &'a Plot, name: &str) -> Option<(&'a Plot, &'a quarter_spice::Series)> {
        self.curves_of(p).into_iter().find(|c| c.0.eq_ignore_ascii_case(name)).map(|c| (c.1, c.2))
    }

    /// How far a value of this run may be off by what the run itself doubts. 0 for a run without that doubt.
    pub fn slack(&self, value: f64) -> f64 {
        if self.rough.is_some() { 1e-3 * value.abs() + 1e-6 } else { 0. }
    }

    /// Why a check that falls within the slack is not made: the doubt itself.
    pub fn slack_why(&self) -> String {
        format!("The limit is decided by digits that the run itself doubts. {}", self.rough.as_deref().unwrap_or_default())
    }
}

/// One `.meas` of one run. `step` names the run of a `.step`, if there are runs, and the curve of a sweep of two sources.
#[derive(Debug, Clone, PartialEq)]
pub struct MeasRow {
    pub step: Option<String>,
    pub m: meas::Measured,
}

/// Why a drawing may be cut off: LTspice and Voltage end every line with a line break, in UTF-16 too, and without the last one
/// a value may be half of itself ("10" of "10k").
pub fn cut_off(bytes: &[u8]) -> Option<&'static str> {
    let end = bytes.strip_suffix(&[0]).unwrap_or(bytes);
    (!quarter_report::ends_its_line(end)).then_some("its last line has no line break, as in a file that was cut off. If the file is whole, add an empty line at its end")
}

/// The same for a file by its name. A netlist ends with `.end`, as LTspice and PSpice write it: without that line nobody can see
/// that a load below the last line is missing, and a limit would pass on what is left.
pub fn cut_off_in(name: &str, bytes: &[u8]) -> Option<&'static str> {
    if !quarter_schematic::is_deck(name) {
        return cut_off(bytes);
    }
    let (text, _) = quarter_schematic::decode(bytes);
    let ends = text.lines().skip(1).any(|l| l.trim().eq_ignore_ascii_case(".end"));
    (!ends).then_some("the netlist has no .end line, as in a file that was cut off. If the file is whole, write .end as its last line")
}

/// Works a drawing out. `beside` is the folder it is in, for the files its commands name; nothing outside that
/// folder is read.
pub fn work(s: &Sheet, title: &str, beside: Option<&Path>, stop: &AtomicBool) -> Answer {
    let (seen, cut) = (Seen::default(), RefCell::new(BTreeMap::new()));
    let files = |name: &str| {
        let text = read_in(beside, name, Some(&seen))?;
        if let Some(why) = model_cut(&text) {
            cut.borrow_mut().insert(name.to_string(), why);
        }
        Some(text)
    };
    let mut a = worked(s, title, &files, stop);
    a.files = seen.sums();
    let cut = cut.take();
    if !cut.is_empty() {
        // Half a model is a model too, with the usual values for what is gone. No number of it is shown.
        a.faults.splice(0..0, cut.into_iter().map(|(n, why)| Said { text: format!("{n}: {why}."), at: None, part: None }));
        a.plots.clear();
        a.runs.clear();
        a.meas.clear();
    }
    a
}

/// Why a file of models may be cut off: a section that never ends, a bracket that stays open, or a last line that has no line
/// break and does not show by itself that it is whole.
fn model_cut(text: &str) -> Option<String> {
    let mut open: Option<&str> = None;
    let (mut last, mut depth) = ("", 0i32);
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with(['*', ';'])) {
        let words: Vec<&str> = line.split_whitespace().collect();
        match (words[0].to_ascii_lowercase().as_str(), &words[1..]) {
            // `.lib NAME` begins a section. `.lib other.lib` reads a file.
            (".lib", [name]) if !name.contains(['.', '/', '\\', '"']) => open = open.or(Some(*name)),
            (".endl", rest) if rest.first().is_none_or(|n| open.is_some_and(|o| o.eq_ignore_ascii_case(n))) => open = None,
            _ => {}
        }
        let turns = line.split(';').next().unwrap_or("").chars().fold(0, |d, c| match c { '(' => d + 1, ')' => d - 1, _ => d });
        depth = if line.starts_with('+') { depth } else { 0 } + turns;
        last = line;
    }
    if let Some(name) = open {
        return Some(format!("the section {name} has no .endl {name}, as in a file that was cut off. Get the file again, or write that line below the section"));
    }
    if depth > 0 {
        return Some("the last model has a bracket that is not closed, as in a file that was cut off. Get the file again".into());
    }
    let comment = text.lines().last().is_none_or(|l| l.trim().is_empty() || l.trim_start().starts_with(['*', ';']));
    let whole = quarter_report::ends_its_line(text) || comment || last.ends_with(')') || last.to_ascii_lowercase().starts_with(".end");
    (!whole).then(|| "the last line has no line break, as in a file that was cut off. If the file is whole, add an empty line at its end".into())
}

fn worked(s: &Sheet, title: &str, files: &dyn Fn(&str) -> Option<String>, stop: &AtomicBool) -> Answer {
    let (text, left) = netlist_with(s, title, files);
    let mut a = Answer { netlist: text, ..Answer::default() };
    a.faults = left.into_iter().map(|(i, text)| Said { text: format!("{text}."), at: None, part: Some(i) }).collect();
    let empty = match s.deck_text() {
        Some(t) => t.lines().skip(1).all(|l| l.trim().is_empty()),
        None => s.parts().next().is_none(),
    };
    if empty || !a.faults.is_empty() {
        return a;
    }
    let say = |f: Fault| place(s, f);
    // `.meas` lines are worked out on the answer; `.step` lines run the circuit once for each step.
    let (measures, plain, mut refused) = meas::read(&a.netlist);
    let (mut levels, plain, refused_steps) = step::read(&plain);
    refused.extend(refused_steps);
    // Values with a tolerance (mc(), gauss() and the others): `.options worst` runs every corner.
    let random = step::random(&plain);
    let draws = step::draws_in(&plain, files);
    if random.worst && draws > 0 {
        if draws > 8 {
            refused.push(Fault { line: 0, about: ".options".into(), message: format!("worst case with {draws} values that have a tolerance would be {} runs; Voltage works out up to 8 values (256 runs)", 1u64 << draws.min(62)) });
        } else {
            levels.insert(0, step::Level { what: step::What::Param("corner".into()), values: (0..1u32 << draws).map(f64::from).collect(), line: 0 });
        }
    }
    // PSpice's `.MC 100 ...`: that many runs, the first with every value as it is written.
    let mut nominal_first = false;
    match step::mc_runs(&plain) {
        Err(f) => refused.push(f),
        // Only where the circuit can be read: a model that is missing is what has to be said then.
        Ok(Some(_)) if draws == 0 && Circuit::parse(&plain, files).is_ok() => refused.push(Fault { line: 0, about: ".mc".into(), message: "Not checked: .MC asks for random runs, and no value of this circuit has a tolerance. Write one, such as R=1 DEV=5% in the .model of a resistor, or {mc(10k,0.05)} for a value".into() }),
        Ok(Some(n)) if !random.worst => {
            nominal_first = true;
            levels.insert(0, step::Level { what: step::What::Param("run".into()), values: (1..=n as u32).map(f64::from).collect(), line: 0 });
        }
        Ok(_) => {}
    }
    let many: usize = levels.iter().map(|l| l.values.len()).product();
    if refused.is_empty() && !levels.is_empty() && many > step::MOST_RUNS {
        refused.push(Fault { line: 0, about: ".step".into(), message: format!("the steps and the random runs together ask for {many} runs; Voltage works out up to {}. Take fewer random runs or fewer steps", step::MOST_RUNS) });
    }
    if !refused.is_empty() {
        a.faults = refused.into_iter().map(say).collect();
        return a;
    }
    if !levels.is_empty() {
        return stepped(a, &levels, &measures, &plain, files, stop, &say, (draws > 0).then_some(random), nominal_first);
    }
    let c = match Circuit::parse(&plain, files) {
        Ok(c) => c,
        Err(f) => {
            a.faults = f.into_iter().map(say).collect();
            return a;
        }
    };
    let params = c.params.clone();
    a.models = quarter_spice::models_used(&c);
    a.unused = c.unused.clone().map(|f| say(f).text);
    (a.plots, a.faults, a.doubts) = solve(c, stop, &say);
    a.rough = rough_of(&a.doubts);
    a.doubts.extend(library_said(&a.netlist));
    if draws > 0 {
        a.doubts.push(Said { text: format!("{draws} value{} of this circuit {} a tolerance, and this one run has each of them at its middle. For random runs write .step param run 1 100 1, for the worst case .options worst.", if draws == 1 { "" } else { "s" }, if draws == 1 { "has" } else { "have" }), at: None, part: None });
    }
    if a.faults.is_empty() {
        a.meas = meas::work_with(&measures, &a.plots, &params).into_iter().map(|m| meas_row(None, m)).collect();
    }
    a
}

/// What a netlist took from Voltage's own library because neither it nor its files had it: the maker's model may be another.
fn library_said(netlist: &str) -> Option<Said> {
    let added = netlist.split_once(LIBRARY_HEAD)?.1;
    let names: Vec<&str> = added.lines().filter_map(|l| {
        let mut w = l.split_whitespace();
        w.next().filter(|k| matches!(*k, ".model" | ".subckt"))?;
        w.next()
    }).collect();
    (!names.is_empty()).then(|| Said { text: format!("{}: Voltage's own model was used, because neither the netlist nor its files have one. The one of the maker can give other numbers.", names.join(", ")), at: None, part: None })
}

/// A result with the run of a `.step` and the curve of a sweep of two sources that it comes from.
fn meas_row(run: Option<&str>, m: meas::Measured) -> MeasRow {
    let step = match (run, &m.curve) {
        (Some(run), Some(curve)) => Some(format!("{run}, {curve}")),
        (run, curve) => run.map(String::from).or_else(|| curve.clone()),
    };
    MeasRow { step, m }
}

/// Works one circuit out: its point of rest, then what it asks for. Gives the plots, the faults and the doubts.
fn solve(mut c: Circuit, stop: &AtomicBool, say: &dyn Fn(Fault) -> Said) -> (Vec<Plot>, Vec<Said>, Vec<Said>) {
    let mut doubted: Vec<Said> = doubts(&c).into_iter().map(say).collect();
    let mut plots = vec![];
    let asked = std::mem::take(&mut c.analyses);
    c.analyses = vec![Analysis::Op];
    match run_noted(&c, stop) {
        Ok((p, notes)) => {
            plots = p;
            doubted.extend(notes.into_iter().map(say));
        }
        // A circuit that never rests, such as an oscillator, can still run in time.
        Err(f) if asked.iter().any(|x| matches!(x, Analysis::Tran { .. })) && quarter_spice::look(&c).is_empty() => doubted.extend(f.into_iter().map(say)),
        Err(f) => return (plots, f.into_iter().map(say).collect(), doubted),
    }
    c.analyses = asked.into_iter().filter(|x| *x != Analysis::Op).collect();
    if !c.analyses.is_empty() {
        match run_noted(&c, stop) {
            Ok((p, notes)) => {
                plots.extend(p);
                doubted.extend(notes.into_iter().map(say));
            }
            Err(f) => return (plots, f.into_iter().map(say).collect(), doubted),
        }
    }
    (plots, vec![], doubted)
}

fn rough_of(doubts: &[Said]) -> Option<String> {
    doubts.iter().find(|d| d.text.contains(quarter_spice::ROUGH)).map(|d| d.text.clone())
}

/// The most doubts of later steps that are shown.
const MOST_LATER: usize = 6;

/// A drawing with `.step`: each run on its own, then all of them as one answer. A fault of one run ends it, and says
/// which run it was. The doubts are those of the first run, and those that only a later run has, with its step.
#[allow(clippy::too_many_arguments)]
fn stepped(mut a: Answer, levels: &[step::Level], measures: &[meas::Meas], plain: &str, files: &dyn Fn(&str) -> Option<String>, stop: &AtomicBool, say: &dyn Fn(Fault) -> Said, random: Option<step::Random>, nominal_first: bool) -> Answer {
    let (mut all, mut later) = (vec![], vec![]);
    // Without a seed one is picked, and said, so the runs can be made again.
    let seed = random.and_then(|r| r.seed).unwrap_or_else(|| std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_secs() % 1_000_000));
    for (i, r) in step::runs(levels).into_iter().enumerate() {
        if stop.load(std::sync::atomic::Ordering::Relaxed) {
            break;
        }
        let draws = random.map(|x| match r.set.first() {
            // Counted and not drawn: each value is its middle one.
            Some((_, run)) if nominal_first && *run == 1. => quarter_spice::expr::Draws::Count,
            first => step::draws_for(&x, seed, if x.worst { first.map_or(0, |f| f.1 as usize) } else { i }),
        });
        let c = match step::circuit_drawn(plain, files, &r, draws) {
            Ok(c) => c,
            Err(f) => {
                a.faults = f.into_iter().map(|f| labelled(say(f), &r.label)).collect();
                return a;
            }
        };
        let models = quarter_spice::models_used(&c);
        let params = c.params.clone();
        a.unused = a.unused.or_else(|| c.unused.clone().map(|f| say(f).text));
        let (plots, faults, doubted) = solve(c, stop, say);
        if !faults.is_empty() {
            a.faults = faults.into_iter().map(|x| labelled(x, &r.label)).collect();
            return a;
        }
        a.rough = a.rough.or_else(|| rough_of(&doubted).map(|d| format!("In the step {}: {d}", r.label)));
        if i == 0 {
            a.doubts = doubted;
            a.doubts.extend(library_said(&a.netlist));
            a.models = models;
        } else {
            let new: Vec<Said> = doubted.into_iter().filter(|d| !a.doubts.iter().any(|x| x.text == d.text)).collect();
            later.extend(new.into_iter().map(|x| labelled(x, &r.label)));
        }
        a.meas.extend(meas::work_with(measures, &plots, &params).into_iter().map(|m| meas_row(Some(&r.label), m)));
        all.push((r, plots));
    }
    let more = later.len().saturating_sub(MOST_LATER);
    a.doubts.extend(later.into_iter().take(MOST_LATER));
    a.runs = step::own(&all);
    let (plots, mut notes) = step::merge(levels, all);
    if more > 0 {
        notes.push(format!("{more} more doubts of single steps are not shown."));
    }
    if let Some(r) = random {
        notes.insert(0, if r.worst { "Worst case: every value with a tolerance at each of its two ends, in every combination.".to_string() } else { format!("Random values from seed {seed}. Write .options seed={seed} to get these runs again.") });
        // How far each .meas spreads over the runs, each curve of a sweep of two sources by itself.
        let mut names: Vec<(&str, Option<&str>)> = a.meas.iter().map(|m| (m.m.name.as_str(), m.m.curve.as_deref())).collect();
        names.sort_unstable();
        names.dedup();
        for (name, curve) in names {
            let of: Vec<&MeasRow> = a.meas.iter().filter(|m| m.m.name == name && m.m.curve.as_deref() == curve).collect();
            let v: Vec<f64> = of.iter().filter_map(|m| m.m.value).collect();
            let missing = of.len() - v.len();
            let n = curve.map_or_else(|| name.to_string(), |c| format!("{name} [{c}]"));
            if let (Some(lo), Some(hi)) = (v.iter().copied().reduce(f64::min), v.iter().copied().reduce(f64::max)) {
                notes.push(format!("{n}: from {lo:.4e} to {hi:.4e} in {} runs{}.", v.len(), if missing > 0 { format!(", not found in {missing}") } else { String::new() }));
            }
        }
    }
    a.plots = plots;
    a.doubts.extend(notes.into_iter().map(|text| Said { text, at: None, part: None }));
    a
}

fn labelled(mut s: Said, label: &str) -> Said {
    s.text = format!("In the step {label}: {}", s.text);
    s
}

/// The netlist of a drawing as [`work`] makes it, for a change that is only for the reader, such as a rating. It reads the files
/// that the drawing names, so it is not for the thread of a window.
pub fn netlist_of(s: &Sheet, title: &str, beside: Option<&Path>) -> String {
    netlist_with(s, title, &files(beside)).0
}

/// The files that were read on the way to an answer, each with the SHA-256 of the bytes that were used. A file that is asked for
/// again is not read again, so that all steps of a run have the same text and the sum is of that text.
#[derive(Debug, Default)]
pub struct Seen(RefCell<BTreeMap<PathBuf, (String, String)>>);

impl Seen {
    /// Where each file really is, and its SHA-256.
    pub fn sums(&self) -> Vec<(PathBuf, String)> {
        self.0.borrow().iter().map(|(file, (sum, _))| (file.clone(), sum.clone())).collect()
    }
}

/// The text of a file that a drawing or a schematic names: one in its own folder or below it, and nothing else.
fn read_in(beside: Option<&Path>, name: &str, seen: Option<&Seen>) -> Option<String> {
    if ours(name) {
        return Some(String::new());
    }
    let root = quarter_report::place::real(beside?).ok()?;
    // The check that it is inside comes after the disk was asked, and asking for \\host\share already signs in there. So the
    // name is looked at first, and so is the text of each link on the way.
    let file = quarter_engine::reach::through_links(&root, &near(&root, name)?).ok()??;
    let file = quarter_report::place::real(file).ok()?;
    let about = file.metadata().ok()?;
    // To open a pipe can wait for ever, so only a plain file is read.
    if !quarter_report::place::lies_in(&file, &root) || !about.is_file() || about.len() > 20_000_000 {
        return None;
    }
    if let Some(text) = seen.and_then(|s| s.0.borrow().get(&file).map(|f| f.1.clone())) {
        return Some(text);
    }
    let bytes = quarter_report::read_file(&file, crate::csv::LARGEST_CAPTURE).ok()?;
    let sum = seen.map(|_| quarter_report::sha256(&bytes));
    // Also UTF-16, as LTspice on Windows saves a file with a "µ" in it.
    let text = quarter_schematic::decode(&bytes).0.trim_start_matches('\u{feff}').to_string();
    if let (Some(s), Some(sum)) = (seen, sum) {
        s.0.borrow_mut().insert(file, (sum, text.clone()));
    }
    Some(text)
}

/// What the commands of a drawing may read: files in its own folder, and nothing else.
pub(crate) fn files(beside: Option<&Path>) -> impl Fn(&str) -> Option<String> + '_ {
    move |name: &str| read_in(beside, name, None)
}

/// The folder of "board.kicad_sch" without a path is "", and that is this one.
fn here(folder: &Path) -> &Path {
    if folder.as_os_str().is_empty() { Path::new(".") } else { folder }
}

/// Files in a folder and below it, as text, and none outside it.
pub fn beside(folder: &Path) -> impl Fn(&str) -> Option<String> + '_ {
    files(Some(here(folder)))
}

/// The same, and `seen` keeps which files were read.
pub fn beside_seen<'a>(folder: &'a Path, seen: &'a Seen) -> impl Fn(&str) -> Option<String> + 'a {
    move |name: &str| read_in(Some(here(folder)), name, Some(seen))
}

/// LTspice's way to keep a name that begins with the wrong letter: "X§U1" is U1.
pub fn plain_name(name: &str) -> &str {
    name.split_once('§').map_or(name, |n| n.1)
}

fn place(s: &Sheet, f: Fault) -> Said {
    let about = plain_name(f.about.split('.').next().unwrap_or_default()).to_string();
    let part = s.parts().find(|(_, p)| p.name().eq_ignore_ascii_case(&about)).map(|(i, _)| i);
    let at = if part.is_none() { nets(s).named(&f.about).map(|n| n.at) } else { None };
    let mut text = f.message;
    // A netlist has lines and no places. What is said of a line of a file begins with that file and line already.
    if s.deck_text().is_some() && f.line > 0 && !text.split(": ").next().is_some_and(|head| head.contains(" line ") && text.contains(": ")) {
        text = format!("Line {}: {text}", f.line);
    }
    // "X§U1" is how the simulator must call it, not a person.
    while let Some(i) = text.find('§') {
        let from = text[..i].rfind(|c: char| !c.is_ascii_alphanumeric()).map_or(0, |j| j + 1);
        text.replace_range(from..i + '§'.len_utf8(), "");
    }
    // A wire without a name has a number that a person has never seen.
    if let (Some(a), Some(_)) = (text.find("the voltage of n0"), at) {
        let from = a + "the voltage of ".len();
        if let Some(end) = text[from..].find(". ") {
            text.replace_range(from..from + end, "the circled wire");
        }
    }
    if text.starts_with("n0") && text.contains(" touches only ") {
        text = text.split_once(" touches only ").map(|(_, r)| format!("A wire or pin touches only {r}")).unwrap_or(text);
    }
    Said { text, at, part }
}

#[cfg(test)]
mod tests {
    use super::*;
    use quarter_schematic::{Item, Placed, Turn};

    /// `.include` with a network path. On Unix "//folder/file" is the plain file, so what is read shows whether the disk
    /// was asked.
    #[test]
    #[cfg(unix)]
    fn a_network_path_in_an_include_is_refused_before_the_disk_is_asked() {
        let d = std::env::temp_dir().join(format!("voltage-include-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("m.lib"), ".model x d\n").unwrap();
        let whole = d.canonicalize().unwrap().join("m.lib").display().to_string();
        let read = files(Some(&d));
        assert!(read("m.lib").is_some() && read(&whole).is_some(), "the file itself is read");
        assert_eq!(read(&format!("/{whole}")), None);
        assert_eq!(read(&format!("//{whole}")), None);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// A link in the folder whose own text is a network path. On Unix "//folder/file" is the plain file in the folder, so what is
    /// read shows whether the link was followed.
    #[test]
    #[cfg(unix)]
    fn a_link_with_a_network_path_is_refused_before_it_is_followed() {
        use std::os::unix::fs::symlink;
        let d = std::env::temp_dir().join(format!("voltage-link-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("models")).unwrap();
        std::fs::write(d.join("models/m.lib"), ".model x d\n").unwrap();
        let whole = d.canonicalize().unwrap().join("models/m.lib").display().to_string();
        let network = format!("/{whole}");
        for (to, name) in [("models/m.lib", "near.lib"), (whole.as_str(), "whole.lib"), ("near.lib", "twice.lib"), ("models", "folder"), (network.as_str(), "net.lib"), ("net.lib", "behind.lib"), ("../secret.lib", "out.lib")] {
            symlink(to, d.join(name)).unwrap();
        }
        let read = files(Some(&d));
        for name in ["near.lib", "whole.lib", "twice.lib", "folder/m.lib"] {
            assert_eq!(read(name).as_deref(), Some(".model x d\n"), "{name}");
        }
        for name in ["net.lib", "behind.lib", "out.lib"] {
            assert_eq!(read(name), None, "{name}");
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Every name of reach::near's own test that leads to a different place stays refused, and a colon in a plain name is a letter.
    #[test]
    fn a_colon_is_refused_only_where_it_can_mean_a_different_place() {
        for name in ["Z:/x", r"Z:\x", "z:x", " C:x", "file://host/x", "smb://host/x", r"\\host\share\a:b", "//host/share/a:b", r"\\?\C:\x", r"\??\C:\x", r"\\.\C:"] {
            assert_eq!(near(Path::new("project"), name), None, "{name}");
        }
        for name in ["run 14:03.csv", "captures/run 14:03.csv", "/work/run 14:03.csv", "10:30.kicad_sch", "a.lib:stream"] {
            // On Windows it is a stream or a drive, whatever stands before it.
            assert_eq!(near(Path::new("project"), name), (!cfg!(windows)).then(|| Path::new("project").join(name)), "{name}");
        }
    }

    /// A model file with a colon in its name is read, and the sum is that of its bytes. It is read once for all steps.
    #[test]
    fn the_files_that_a_run_read_have_their_sums() {
        let d = std::env::temp_dir().join(format!("voltage-files-seen-{}", std::process::id()));
        std::fs::create_dir_all(d.join("models")).unwrap();
        let name = if cfg!(windows) { "models/a.lib" } else { "models/rev 1:2.lib" };
        std::fs::write(d.join(name), ".model x d\n").unwrap();
        let seen = Seen::default();
        {
            let read = beside_seen(&d, &seen);
            assert_eq!(read(name).as_deref(), Some(".model x d\n"));
            assert_eq!(read("models/none.lib"), None);
            std::fs::write(d.join(name), ".model y d\n").unwrap();
            assert_eq!(read(name).as_deref(), Some(".model x d\n"), "one run has one text");
        }
        assert_eq!(seen.sums(), [(quarter_report::place::real(d.join(name)).unwrap(), quarter_report::sha256(b".model x d\n"))]);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn what_is_wrong_points_at_its_place() {
        let mut s = Sheet::default();
        let go = |s: &Sheet| work(s, "t", None, &AtomicBool::new(false));
        assert_eq!(go(&s), Answer { netlist: "* t\n.end\n".into(), ..Answer::default() }, "an empty sheet is not a mistake");
        s.items.push(Item::Part(Placed::new("voltage", (0, 0), Turn::default(), "V1", "5")));
        s.items.push(Item::Part(Placed::new("res", (-16, 0), Turn::default(), "R1", "1k")));
        assert!(go(&s).faults[0].text.contains("no ground"));
        s.items.push(Item::Flag((0, 96), "0".into()));
        let a = go(&s);
        assert_eq!((a.faults.len(), a.plots.len()), (0, 1));
        s.items.push(Item::Part(Placed::new("OpAmps\\opamp", (400, 0), Turn::default(), "U1", "nothing")));
        let a = go(&s);
        assert_eq!(a.faults[0].part, Some(4));
        assert!(a.faults[0].text.starts_with("U1 uses the subcircuit nothing"), "{}", a.faults[0].text);
        s.items.pop();
        s.items.push(Item::Text { at: (0, 0), text: ".include ../secret.txt".into(), command: true, look: "Left 2".into() });
        assert!(go(&s).faults[0].text.contains("was not found"));
    }

    #[test]
    fn a_step_works_the_drawing_out_once_for_each_value() {
        let mut s = Sheet::default();
        let go = |s: &Sheet| work(s, "t", None, &AtomicBool::new(false));
        s.items.push(Item::Part(Placed::new("voltage", (0, 0), Turn::default(), "V1", "{X}")));
        s.items.push(Item::Part(Placed::new("res", (-16, 0), Turn::default(), "R1", "1k")));
        s.items.push(Item::Flag((0, 96), "0".into()));
        let text = |t: &str| Item::Text { at: (0, 200), text: t.into(), command: true, look: "Left 2".into() };
        s.items.push(text(".param X=1"));
        s.items.push(text(".step param X list 1 2 3"));
        let a = go(&s);
        assert!(a.faults.is_empty(), "{:?}", a.faults);
        let titles: Vec<&str> = a.plots.iter().map(|p| p.title).collect();
        assert_eq!(titles, ["Operating point", "Steps at rest"]);
        assert_eq!((a.plots[1].axis.as_str(), a.plots[1].x.clone()), ("X", vec![1., 2., 3.]));
        assert!(a.doubts.iter().any(|d| d.text.starts_with("3 runs of .step")), "{:?}", a.doubts);
        s.items.push(text(".meas op i FIND I(V1) AT=0"));
        s.items.push(text(".meas op never WHEN I(V1)=5"));
        let a = go(&s);
        assert_eq!(a.meas.len(), 6, "two .meas in each of three steps: {:?}", a.meas);
        assert_eq!(a.meas[2].step.as_deref(), Some("X=2"));
        assert!(a.meas.iter().filter(|r| r.m.name == "never").all(|r| r.m.value.is_none()));
        let i: Vec<f64> = a.meas.iter().filter(|r| r.m.name == "i").map(|r| r.m.value.unwrap()).collect();
        assert!((i[1] / i[0] - 2.).abs() < 1e-9, "{i:?}");
        s.items.truncate(s.items.len() - 2);
        // A value with a tolerance over random runs: the seed is said, and the spread.
        let r1 = s.items.iter().position(|i| matches!(i, Item::Part(p) if p.name() == "R1")).unwrap();
        s.items[r1] = Item::Part(Placed::new("res", (-16, 0), Turn::default(), "R1", "{mc(1k,0.1)}"));
        s.items.push(text(".options seed=7"));
        let a = go(&s);
        assert!(a.doubts.iter().any(|d| d.text.starts_with("Random values from seed 7")), "{:?}\n{}", a.doubts, a.netlist);
        assert_eq!(go(&s).plots, a.plots, "the same seed gives the same runs");
        s.items.pop();
        s.items[r1] = Item::Part(Placed::new("res", (-16, 0), Turn::default(), "R1", "1k"));
        s.items.push(text(".step temp 0 1 1"));
        s.items.push(text(".step temp 0 1 1"));
        s.items.push(text(".step temp 0 1 1"));
        let a = go(&s);
        assert!(a.faults[0].text.contains("fourth .step"), "{:?}", a.faults);
    }
}
