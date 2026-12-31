//! What a simulation says, as a page and a workbook: the voltages at rest, each curve with its numbers, the netlist, and
//! what was not looked at. For a drawing that was worked out, and not only for a folder of scope captures.

use std::path::Path;

use gpui::Context;
use quarter_kit::report::{As, keep_unless};
use quarter_report::{Cell, Code, Curve, Part, Plot as Axes, Report, Source, Table, Worst, sha256, today};
use quarter_report::Verdict;
use voltage::work::Answer;

use crate::state::{Front, Volt, plural};

/// The report of one drawing and its answer.
/// `unsaved` is the drawing as it stands, when it differs from its file: the report is of it, and says so.
pub fn simulation_report(title: &str, file: Option<&Path>, unsaved: Option<&quarter_schematic::Sheet>, answer: &Answer) -> Report {
    let mut r = Report {
        title: title.to_string(),
        made_by: format!("Voltage {}", env!("CARGO_PKG_VERSION")),
        date: today(),
        summary: format!("{}, {} in the longest.", plural(answer.plots.len(), "analysis", "analyses"), plural(answer.plots.iter().map(|p| p.x.len().max(1)).max().unwrap_or(0), "point", "points")),
        last_word: "This report shows what the simulator worked out from the drawing. Whether the circuit does what it should is for the engineer.".into(),
        ..Report::default()
    };
    let name = file.and_then(|f| f.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| title.to_string());
    match unsaved {
        // The file on disk is not what was simulated.
        Some(sheet) => r.sources.push(Source { name: format!("{name}, the drawing as shown, not saved"), sha256: sha256(&sheet.bytes()) }),
        None => {
            if let Some(bytes) = file.and_then(|f| std::fs::read(f).ok()) {
                r.sources.push(Source { name, sha256: sha256(&bytes) });
            }
        }
    }
    // What was asked for and not worked out stands first, as not checked: the values at rest alone would read as all of it.
    if !answer.faults.is_empty() {
        r.summary += " Not all of it was worked out.";
        r.own = Some((Worst::Open, "Not done: part of what the drawing asks for was not worked out.".into()));
        r.skipped.extend(answer.faults.iter().map(|f| ("Not done".to_string(), f.text.clone())));
    }
    for plot in &answer.plots {
        r.parts.push(Part::Head(plot.title.to_string()));
        if plot.title == "Operating point" || plot.x.len() < 2 {
            let rows = plot.series.iter().map(|s| vec![Cell::from(s.name.as_str()), Cell::Value(s.values.first().copied().unwrap_or(f64::NAN), s.unit), Cell::from(s.unit)]).collect();
            r.parts.push(Part::Table(Table { title: "At rest".into(), head: ["Name", "Value", "Unit"].map(String::from).to_vec(), rows }));
            continue;
        }
        // A curve of an AC run is complex: its size in dB and its phase in degrees, as the window draws them. The real part
        // alone, called a voltage, is no number of the circuit.
        // The last of each: inside a subcircuit or a part, so it is not drawn. It is in the workbook all the same.
        // With .step each curve is on the points of its own run: a short pulse can fall between points that the runs share.
        let columns: Vec<(String, &str, Vec<f64>, bool, &quarter_spice::Plot)> = answer.curves_of(plot).into_iter().flat_map(|(name, own, s)| {
            if s.imag.is_empty() {
                return vec![(name, s.unit, s.values.clone(), s.inner, own)];
            }
            let z = || s.values.iter().zip(&s.imag);
            let phase: Vec<f64> = z().map(|(re, im)| im.atan2(*re).to_degrees()).collect();
            vec![(format!("|{name}|"), "dB", z().map(|(re, im)| 20. * re.hypot(*im).max(1e-30).log10()).collect(), s.inner, own), (format!("{name} phase"), "°", voltage::measure::unwrap(&phase), s.inner, own)]
        }).collect();
        // A log axis is drawn as the powers of ten, and says so.
        let x_of = |p: &quarter_spice::Plot| -> Vec<f64> { if plot.log { p.x.iter().map(|v| v.max(f64::MIN_POSITIVE).log10()).collect() } else { p.x.clone() } };
        let (x_label, x_unit) = (if plot.log { format!("{}, log10 of", plot.axis) } else { plot.axis.clone() }, plot.axis_unit.to_string());
        let drawn: Vec<_> = columns.iter().filter(|c| !c.3).collect();
        for c in together(plot, &answer.netlist, &x_label, &x_unit, &mut r.aside) {
            r.parts.push(Part::Curve(c));
        }
        for (name, unit, y, _, own) in drawn.iter().take(12) {
            r.parts.push(Part::Curve(Curve {
                title: name.clone(),
                aside: unit.to_string(),
                x: x_of(own),
                y: y.clone(),
                plot: Some(Axes { x_label: x_label.clone(), x_unit: x_unit.clone(), y_label: String::new(), y_unit: unit.to_string(), name: name.clone(), ..Axes::default() }),
                ..Curve::default()
            }));
        }
        if drawn.len() > 12 {
            r.aside.push(format!("{}: only the first 12 of its {} curves are drawn. All are in the workbook.", plot.title, drawn.len()));
        }
        let longest = columns.iter().map(|c| c.4.x.len()).max().unwrap_or(plot.x.len());
        if longest > 100_000 {
            r.aside.push(format!("{}: only the first 100000 of its {longest} points are in the workbook.", plot.title));
        }
        // All of it for the workbook, as numbers. A run with points of its own has them in a column before its curves.
        let mut head = vec![];
        let mut cells: Vec<&[f64]> = vec![];
        let mut last: Option<&quarter_spice::Plot> = None;
        if columns.is_empty() {
            head.push(format!("{} ({})", plot.axis, plot.axis_unit));
            cells.push(&plot.x);
        }
        for (name, unit, y, _, own) in &columns {
            if !last.is_some_and(|p| std::ptr::eq(p, *own)) {
                head.push(format!("{} ({})", plot.axis, plot.axis_unit));
                cells.push(&own.x);
                last = Some(*own);
            }
            head.push(format!("{name} ({unit})"));
            cells.push(y);
        }
        let rows = (0..longest.min(100_000)).map(|i| cells.iter().map(|c| c.get(i).map_or(Cell::Empty, |v| Cell::Value(*v, ""))).collect()).collect();
        r.parts.push(Part::Sheet(Table { title: plot.title.to_string(), head, rows }));
    }
    if !answer.meas.is_empty() {
        // Every .meas, with its step: one that found nothing says so, and has no number.
        let rows = answer.meas.iter().map(|x| vec![Cell::from(x.step.as_deref().unwrap_or("")), Cell::from(x.m.name.as_str()), x.m.value.map_or(Cell::from("not found"), |v| Cell::Value(v, x.m.unit)), Cell::from(x.m.unit), Cell::from(x.m.why.as_deref().unwrap_or(""))]).collect();
        r.parts.push(Part::Table(Table { title: "Measured (.meas)".into(), head: ["Step", "Name", "Value", "Unit", "Note"].map(String::from).to_vec(), rows }));
    }
    for d in &answer.doubts {
        r.aside.push(d.text.clone());
    }
    for m in &answer.models {
        r.aside.push(m.clone());
    }
    r.parts.push(Part::Code(Code { title: "Netlist".into(), first: 1, lines: answer.netlist.lines().map(String::from).collect(), marked: None, note: String::new() }));
    r.how.push("Each analysis is worked out by Voltage's own simulator, from the drawing as it stood. Values are in plain units.".into());
    r
}

/// Curves of one trace that are laid over one another in a report, at most.
const MOST_TOGETHER: usize = 24;
/// Traces that have such a picture.
const MOST_PICTURES: usize = 3;

/// The runs of a `.step` over one another, a picture for each trace: what the sweep does is seen at a glance. The single curves
/// come after it.
fn together(plot: &quarter_spice::Plot, netlist: &str, x_label: &str, x_unit: &str, aside: &mut Vec<String>) -> Vec<Curve> {
    let base = |n: &str| n.split_once(" [").map(|(a, _)| a.to_string());
    let mut names: Vec<String> = voltage::deck::shown(netlist);
    names.extend(plot.series.iter().filter(|s| !s.inner && s.unit == "V").filter_map(|s| base(&s.name)));
    let mut done: Vec<String> = vec![];
    let mut out = vec![];
    for name in names {
        if out.len() == MOST_PICTURES {
            break;
        }
        if done.iter().any(|d| d.eq_ignore_ascii_case(&name)) {
            continue;
        }
        done.push(name.clone());
        let runs: Vec<&quarter_spice::Series> = plot.series.iter().filter(|s| base(&s.name).is_some_and(|b| b.eq_ignore_ascii_case(&name)) && s.values.len() == plot.x.len()).collect();
        if runs.len() < 2 {
            continue;
        }
        let ac = runs.iter().any(|s| !s.imag.is_empty());
        let y = |s: &quarter_spice::Series| if s.imag.is_empty() { s.values.clone() } else { voltage::measure::decibels(&s.values, &s.imag) };
        // The key has room for a few names. With more runs it would run out of the picture.
        let few = runs.len() <= 5;
        let label = |s: &quarter_spice::Series| if few { s.name.split_once(" [").map_or(String::new(), |(_, l)| l.trim_end_matches(']').to_string()) } else { String::new() };
        if runs.len() > MOST_TOGETHER {
            aside.push(format!("{}: the picture of {name} has the first {MOST_TOGETHER} of its {} runs. All are in the workbook, and every one is held against the limits.", plot.title, runs.len()));
        }
        let unit = if ac { "dB" } else { runs[0].unit };
        out.push(Curve {
            title: format!("{name}, {} runs together", runs.len()),
            aside: unit.to_string(),
            x: if plot.log { plot.x.iter().map(|v| v.max(f64::MIN_POSITIVE).log10()).collect() } else { plot.x.clone() },
            y: y(runs[0]),
            plot: Some(Axes { x_label: x_label.into(), x_unit: x_unit.into(), y_label: String::new(), y_unit: unit.to_string(), name: label(runs[0]), over: runs[1..].iter().take(MOST_TOGETHER - 1).map(|s| (label(s), y(s))).collect(), ..Axes::default() }),
            ..Curve::default()
        });
    }
    out
}

/// The report with how far each `.meas` spreads over the runs of a `.step` or of `.MC`, and how many runs pass its limit.
pub fn with_spread(mut r: Report, answer: &Answer, verdicts: &[Verdict]) -> Report {
    let all = voltage::meas_stats::over(&answer.meas, verdicts);
    if all.is_empty() {
        return r;
    }
    let rows = all.iter().map(|s| {
        let held = s.passed + s.failed + s.open;
        let value = |v: f64| Cell::Shown(v, quarter_report::text(v, s.unit));
        vec![Cell::from(s.name.as_str()), Cell::from(format!("{} of {}", s.found, s.found + s.missing)), value(s.min), value(s.mean), value(s.max), value(s.sd), Cell::from(if held == 0 { "no limit".to_string() } else { format!("{} of {held}, {:.0} %", s.passed, s.passed as f64 / held as f64 * 100.) })]
    }).collect();
    r.parts.push(Part::Table(Table { title: "Spread over the runs".into(), head: ["Name", "Runs with a value", "Lowest", "Mean", "Highest", "Standard deviation", "Runs that pass"].map(String::from).to_vec(), rows }));
    r
}

/// The report with the limits of the drawing: PASS, FAIL and Not checked as the window shows them, and every limit that could
/// not be read as not checked.
pub fn with_limits(mut r: Report, verdicts: &[Verdict], limits: usize, bad: &[(usize, String)], unread: &[(String, String)]) -> Report {
    r.places = vec!["Of".into()];
    r.verdicts = verdicts.to_vec();
    r.limits = limits;
    r.margins = true;
    r.lines_unread = bad.iter().map(|b| b.0).collect();
    r.skipped.extend(unread.iter().map(|(text, why)| (format!("The limit \"{text}\" in the drawing"), why.clone())));
    r
}

/// The report with the worst case of the tolerances: each limit once more with its worst value and the parts there, the
/// tolerances that were used, how the runs were chosen, and what was not varied.
pub fn with_worst(mut r: Report, w: &voltage::spread::Worst) -> Report {
    r.limits += w.limits;
    r.verdicts.extend(w.verdicts());
    r.parts.push(Part::Head("Worst case of the tolerances".into()));
    r.parts.push(Part::Text(format!("{}. {}{}", w.headline().trim_end_matches('.'), w.how(), w.yield_words().map_or(String::new(), |y| format!(" {y}")))));
    let number = |v: Option<f64>, row: &voltage::spread::Row| v.map_or(Cell::Empty, |v| Cell::Shown(v, row.number(v)));
    let rows = w.rows.iter().map(|x| vec![Cell::from(x.of()), Cell::from(x.answer.word()), Cell::from(x.range()), number(x.drawn, x), number(x.lowest.as_ref().map(|l| l.0), x), number(x.highest.as_ref().map(|h| h.0), x), Cell::from(x.worst_with.as_str()), Cell::from(x.moved_words(&w.parts.vary)), Cell::from(x.answer.why())]).collect();
    r.parts.push(Part::Table(Table { title: format!("Limits over {} runs", w.runs), head: ["Limit", "Verdict", "Range", "As drawn", "Lowest", "Highest", "Worst with", "Moved by", "Note"].map(String::from).to_vec(), rows }));
    let rows = w.parts.vary.iter().map(|v| vec![Cell::from(v.name.as_str()), Cell::Value(v.value, v.unit), Cell::from(voltage::spread::percent_text(v.tol)), Cell::from(if v.own { "in the drawing" } else { "the usual one" })]).collect();
    r.parts.push(Part::Table(Table { title: "Tolerances used".into(), head: ["Part", "Value", "Tolerance", "From"].map(String::from).to_vec(), rows }));
    let still = w.parts.still_words();
    if !still.is_empty() {
        r.parts.push(Part::Text(still));
    }
    r.how.push("Worst case: the drawing is worked out once for each combination of values, and every limit is held in every run. Which part moves a limit is found by moving each part alone to both of its ends.".into());
    r
}

/// The report with every part held against its ratings. A rating that is given is a check like a limit. A part without one is
/// in the table as Not checked, and is no check that was asked for.
pub fn with_ratings(mut r: Report, k: &voltage::stress::Table) -> Report {
    if k.rows.is_empty() {
        return r;
    }
    let found = |x: &voltage::stress::Row| x.value.map_or_else(String::new, |v| quarter_report::text(v, x.unit));
    let when = |x: &voltage::stress::Row| [x.when.map(|w| w.words()), x.step.clone()].into_iter().flatten().collect::<Vec<_>>().join(", ");
    let rated: Vec<Verdict> = k.rows.iter().filter(|x| x.rated.is_some()).map(|x| Verdict { place: vec![x.name.clone()], what: format!("{}, rated", x.what), value: x.value, found: found(x), least: None, most: x.rated.map(|v| v * k.derate), unit: x.unit.to_string(), answer: x.answer.clone() }).collect();
    r.limits += rated.len();
    r.verdicts.extend(rated);
    if r.places.is_empty() {
        r.places = vec!["Of".into()];
    }
    r.parts.push(Part::Head("Ratings of the parts".into()));
    r.parts.push(Part::Text(format!("{} At most {} of a rating is allowed.", k.headline(), voltage::spread::percent_text(k.derate))));
    let rows = k.rows.iter().map(|x| vec![Cell::from(x.name.as_str()), Cell::from(x.what), x.value.map_or(Cell::Empty, |v| Cell::Shown(v, found(x))), Cell::from(when(x)), x.rated.map_or(Cell::Empty, |v| Cell::Shown(v, quarter_report::exact(v, x.unit))), Cell::from(x.used().map_or_else(String::new, voltage::stress::percent)), Cell::from(x.answer.word()), Cell::from(x.why(k.derate))]).collect();
    r.parts.push(Part::Table(Table { title: "Each part in this run".into(), head: ["Part", "What", "In this run", "When", "Rated", "Used", "Verdict", "Note"].map(String::from).to_vec(), rows }));
    r.aside.extend(k.notes.iter().cloned());
    r.how.push("Ratings: a voltage and a peak current are held at the highest point of the run. Power, ripple current and the average current of a diode are means of a run that is at rest or repeats.".into());
    r
}

/// A scope capture as it was held against a simulated curve.
pub(crate) struct Compared {
    pub file: String,
    /// The one channel that was compared, and its unit.
    pub channel: String,
    pub unit: String,
    pub trace: String,
    pub shift: String,
    pub band: String,
    pub answer: quarter_report::limits::Answer,
    pub said: String,
    /// Points outside the band, of the points compared.
    pub counted: Option<(usize, usize)>,
    /// The channels of the file that were not compared.
    pub others: Vec<String>,
    pub sha256: Option<String>,
    pub made_up: bool,
    /// On the time of the run, one value of each for each time.
    pub time: Vec<f64>,
    pub capture: Vec<f64>,
    pub simulated: Vec<f64>,
    pub low: Vec<f64>,
    pub high: Vec<f64>,
}

/// The report with a capture held against the simulation: a check of its own, its picture, and the file it came from.
pub(crate) fn with_capture(mut r: Report, c: Compared) -> Report {
    if r.places.is_empty() {
        r.places = vec!["Of".into()];
    }
    r.limits += 1;
    let found = c.counted.map_or_else(String::new, |(out, all)| format!("{out} of {all} points outside"));
    r.verdicts.push(Verdict { place: vec![format!("{}, {} against {}", c.file, c.channel, c.trace)], what: format!("Capture within {} of the simulation", c.band), value: None, found, least: None, most: None, unit: String::new(), answer: c.answer.clone() });
    r.parts.push(Part::Head("Scope capture against the simulation".into()));
    r.parts.push(Part::Text(format!("{}: {}", c.answer.word(), c.said)));
    let mut facts = vec![("Capture".to_string(), c.file.clone()), ("Compared".to_string(), format!("{} with {}", c.channel, c.trace)), ("Band".to_string(), c.band.clone()), ("Capture moved by".to_string(), c.shift.clone())];
    if !c.others.is_empty() {
        facts.push(("Channels not compared".to_string(), c.others.join(", ")));
    }
    r.parts.push(Part::Facts(facts));
    if c.made_up {
        r.parts.push(Part::Text("This capture is a made-up example that came with Voltage. No scope measured it.".into()));
    }
    if !c.time.is_empty() {
        let mut over = vec![("Simulation".to_string(), c.simulated)];
        if !c.low.is_empty() {
            over.push(("Band, low".to_string(), c.low));
            over.push(("Band, high".to_string(), c.high));
        }
        r.parts.push(Part::Curve(Curve {
            title: format!("{} and {}", c.channel, c.trace),
            x: c.time,
            y: c.capture,
            plot: Some(Axes { x_label: "Time".into(), x_unit: "s".into(), y_unit: c.unit, name: "Capture".into(), over, ..Axes::default() }),
            ..Curve::default()
        }));
    }
    if let Some(sha256) = c.sha256 {
        r.sources.push(Source { name: c.file, sha256 });
    }
    r
}

/// Why no report of the simulation may be written now, or None. While a run is going, the answer on show is of the drawing
/// before the change (gate blocker 2, trigger B); with nothing worked out there is nothing to report.
pub fn no_report(working: bool, answered: bool) -> Option<&'static str> {
    if working {
        Some("The circuit is being worked out. Save the report when it is done.")
    } else if !answered {
        Some("There is no result for this drawing yet. Run the simulation first (F5), then save the report.")
    } else {
        None
    }
}

impl Volt {
    /// Save report… and Export to Excel… for the drawing that was worked out.
    pub fn write_simulation(&mut self, kind: As, cx: &mut Context<Self>) {
        // With another page in front, the report would be of a drawing that nobody sees.
        match self.front() {
            Front::Circuit => {}
            Front::Start => return self.say("No circuit is open. Click New circuit, or open an example, then save the report.", false, cx),
            _ => return self.say("This page has no simulation report. Open a circuit, then save its report.", false, cx),
        }
        // A file that changed a moment ago is read first: the person sees the new answer before any of it is written.
        if self.look_behind(true, cx) {
            let why = self.behind.said().unwrap_or_else(|| "The files changed on disk and were read again.".into());
            return self.say(format!("{why} Nothing was written. Look at the answer, then try again."), false, cx);
        }
        // The ratings and the source of the report would be of a drawing that is not the one on the disk.
        if let Some(why) = self.behind.answer_said() {
            return self.say(format!("{why} Nothing was written."), false, cx);
        }
        // An answer of the drawing as it was before a change is no answer of this one.
        if let Some(why) = no_report(self.working, !self.answer.plots.is_empty()) {
            return self.say(why, false, cx);
        }
        let unsaved = (self.desk.is_dirty() || self.file.is_none()).then_some(&self.desk.sheet);
        let r = simulation_report(&self.title, self.file.as_deref(), unsaved, &self.answer);
        let l = &self.limits;
        let r = with_spread(with_limits(r, &l.verdicts, l.count, &l.bad, &l.unread_in_drawing), &self.answer, &l.verdicts);
        if self.spread.running.is_some() {
            return self.say("The worst case is being worked out. Save the report when it is done, or stop it.", false, cx);
        }
        let r = match &self.spread.result { Some(w) => with_worst(r, w), None => r };
        // A rating typed a moment ago: the table is on its way.
        let Some(table) = &self.ratings.table else {
            return self.say("The ratings are being checked. Save the report in a moment.", false, cx);
        };
        let r = with_ratings(r, table);
        let mut r = match self.compared(cx) { Some(c) => with_capture(r, c), None => r };
        if !self.measured.is_empty() {
            r.parts.push(Part::Text("Scope curves were also drawn over the simulation on the screen. They were not compared, and are not in this report.".into()));
        }
        let folder = self.file.as_ref().and_then(|f| f.parent()).map(Path::to_path_buf).unwrap_or_default();
        let name = self.title.clone();
        // The dialog can stand open for minutes, and the verdicts are of the files as they were before it.
        let mut seen = self.behind.as_seen(true);
        let not_over = move |_: &mut Self, _: &Path| crate::limits::moved_since(&mut seen).map(|m| format!("{m} Look at the answer, then save the report again"));
        keep_unless(&r, kind, &folder, &name, not_over, cx, |s: &mut Self, text, good, cx| s.say(text, good, cx));
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicBool;

    use super::*;
    use quarter_schematic::{Item, Placed, Sheet, Turn};

    /// A drawing that was worked out is handed in: the voltages at rest, the curves, the netlist, and the not-checked section.
    #[test]
    fn a_simulation_makes_a_report_with_its_numbers() {
        let divider = voltage::samples::SAMPLES.iter().find(|s| s.id == "divider").unwrap();
        let a = voltage::work::work(&divider.sheet(), divider.title, None, &AtomicBool::new(false));
        let r = simulation_report(divider.title, None, None, &a);
        let page = quarter_report::page::page(&r);
        for want in ["Operating point", "V(out)", "6.88", "Netlist", "Not checked"] {
            assert!(page.contains(want), "{want}: {}", &page[..page.len().min(3000)]);
        }
        // No scope file was read for it, so it says nothing of the readers of scope files.
        assert!(!page.contains("Readers not proven") && !page.contains("Rigol"), "{}", &page[..page.len().min(3000)]);
        assert!(quarter_report::book::book(&r).is_ok());
    }

    /// The example with limits: its report said nothing of the limit that failed.
    #[test]
    fn the_report_has_the_limits_of_the_drawing() {
        let s = voltage::samples::SAMPLES.iter().find(|s| s.id == voltage::samples::WORKED).unwrap();
        let a = voltage::work::work(&s.sheet(), s.title, None, &AtomicBool::new(false));
        let (all, unread) = voltage::sim_check::in_drawing(&a.netlist);
        let n = all.len();
        let v = voltage::sim_check::check(&a, &quarter_report::limits::Limits { title: String::new(), all });
        let r = with_limits(simulation_report(s.title, None, None, &a), &v, n, &[], &unread);
        assert!(r.headline().starts_with("1 of 2 checks failed"), "{}", r.headline());
        let page = quarter_report::page::page(&r);
        assert!(page.contains("PASS") && page.contains("FAIL") && page.contains("vtop"));
        // A line that was not read is not checked, and never left out.
        let r = with_limits(simulation_report(s.title, None, None, &a), &[], 0, &[(3, "no unit".into())], &[("vout 3".into(), "no unit".into())]);
        assert!(r.headline().starts_with("Not everything was checked"), "{}", r.headline());
    }

    /// The worst case stands in the report with its tolerances, its seed and what was not varied, and a limit that fails there
    /// makes the first line a failure although it holds as drawn.
    #[test]
    fn the_report_has_the_worst_case() {
        let s = voltage::samples::SAMPLES.iter().find(|s| s.id == "divider").unwrap();
        let (limits, bad) = voltage::sim_check::read_lines("V(out) value 6.84..7 V");
        assert!(bad.is_empty());
        let a = voltage::work::work(&s.sheet(), s.title, None, &AtomicBool::new(false));
        let v = voltage::sim_check::check(&a, &limits);
        let mut c = voltage::spread::Check::new(s.sheet(), s.title.into(), None, limits.all, 0, Default::default()).unwrap();
        while c.next(&AtomicBool::new(false)) {}
        let r = with_worst(with_limits(simulation_report(s.title, None, None, &a), &v, 1, &[], &[]), &c.finish());
        assert!(r.headline().starts_with("1 of 2 checks failed"), "{}", r.headline());
        let page = quarter_report::page::page(&r);
        for want in ["Worst case of the tolerances", "R1 +1 %, R2 \u{2212}1 %", "seed 1", "Tolerances used", "Not varied: V1 (a source)"] {
            assert!(page.contains(want), "{want}");
        }
        assert!(quarter_report::book::book(&r).is_ok());
    }

    /// A rating that fails makes the first line a failure. Parts without a rating stand in the table as Not checked, and a drawing
    /// without any rating has the first line that it had.
    #[test]
    fn the_report_has_the_ratings() {
        let mut s = voltage::samples::SAMPLES.iter().find(|s| s.id == "divider").unwrap().sheet();
        let report = |s: &Sheet| {
            let a = voltage::work::work(s, "divider", None, &AtomicBool::new(false));
            let bare = simulation_report("divider", None, None, &a);
            (bare.headline(), with_ratings(bare, &voltage::stress::table(s, &a)))
        };
        let (was, r) = report(&s);
        assert_eq!(r.headline(), was);
        assert!(quarter_report::page::page(&r).contains("no part has a rating yet"));
        let (i, p) = s.parts().find(|(_, p)| p.name() == "R1").unwrap();
        let power = &voltage::stress::ratings_of(p)[0];
        voltage::stress::set_rating(&mut s, i, power, "1u");
        let r = report(&s).1;
        assert!(r.headline().starts_with("1 of 1 check"), "{}", r.headline());
        let page = quarter_report::page::page(&r);
        for want in ["Ratings of the parts", "Each part in this run", "FAIL", "80 %"] {
            assert!(page.contains(want), "{want}");
        }
        assert!(quarter_report::book::book(&r).is_ok());
    }

    /// Gate blocker 1: the AC report drew the real part of V(out) and called it volts: 0.50 V at the 1 kHz corner, where
    /// the window says -3 dB. It is the size in dB and the phase, as the window draws them.
    #[test]
    fn an_ac_report_has_the_size_in_db_and_the_phase() {
        let low = voltage::samples::SAMPLES.iter().find(|s| s.id == "low-pass").unwrap();
        let a = voltage::work::work(&low.sheet(), low.title, None, &AtomicBool::new(false));
        let r = simulation_report(low.title, None, None, &a);
        let ac = a.plots.iter().find(|p| p.series.iter().any(|s| !s.imag.is_empty())).expect("an AC run");
        let sheet = r.parts.iter().find_map(|p| match p { Part::Sheet(t) if t.title == ac.title => Some(t), _ => None }).unwrap();
        let at = sheet.head.iter().position(|h| h == "|V(out)| (dB)").unwrap_or_else(|| panic!("{:?}", sheet.head));
        assert!(sheet.head.iter().any(|h| h == "V(out) phase (°)"), "{:?}", sheet.head);
        // The row nearest 1 kHz.
        let row = sheet.rows.iter().min_by(|a, b| { let f = |r: &Vec<Cell>| if let Cell::Value(v, _) = r[0] { (v.log10() - 3.).abs() } else { f64::INFINITY }; f(a).total_cmp(&f(b)) }).unwrap();
        let Cell::Value(db, _) = row[at] else { panic!() };
        assert!((db + 3.01).abs() < 0.3, "{db} dB at 1 kHz");
        assert!(r.parts.iter().any(|p| matches!(p, Part::Curve(c) if c.title == "|V(out)|" && c.aside == "dB")));
    }

    /// Gate blocker 2, trigger C: a changed drawing that was not saved was reported with the SHA-256 of the file on disk.
    #[test]
    fn a_report_of_an_unsaved_drawing_names_the_drawing_and_not_the_file() {
        let divider = voltage::samples::SAMPLES.iter().find(|s| s.id == "divider").unwrap();
        let sheet = divider.sheet();
        let a = voltage::work::work(&sheet, divider.title, None, &AtomicBool::new(false));
        let r = simulation_report(divider.title, None, Some(&sheet), &a);
        assert_eq!(r.sources.len(), 1);
        assert!(r.sources[0].name.contains("not saved") && r.sources[0].sha256 == sha256(&sheet.bytes()), "{:?}", r.sources);
    }

    /// Gate blocker 2, trigger B, as a rule with no window: no report while a run is working, also when an answer is there.
    #[test]
    fn no_report_is_written_while_a_run_is_working() {
        assert!(no_report(true, true).is_some_and(|w| w.contains("being worked out")));
        assert!(no_report(false, false).is_some_and(|w| w.contains("Run the simulation")));
        assert_eq!(no_report(false, true), None);
    }

    /// A drawing with parts whose pins are named, and its commands.
    fn drawn(parts: &[(&str, &str, &str, [&str; 2])], commands: &[&str]) -> Sheet {
        let mut s = Sheet::default();
        for (i, (sym, name, value, nets)) in parts.iter().enumerate() {
            let p = Placed::new(sym, (i as i32 * 192, 0), Turn::default(), name, value);
            for (pin, net) in p.pins().into_iter().zip(*nets) {
                s.items.push(Item::Flag(pin, (*net).into()));
            }
            s.items.push(Item::Part(p));
        }
        for (i, c) in commands.iter().enumerate() {
            s.items.push(Item::Text { at: (0, 320 + 48 * i as i32), text: (*c).into(), command: true, look: "Left 2".into() });
        }
        s
    }

    /// The rest works and the AC run that was asked for does not: the report says so first, not only the window.
    #[test]
    fn a_report_says_first_what_was_not_worked_out() {
        let s = drawn(&[("voltage", "V1", "PULSE(0 5 0 1u 1u 5m 10m)", ["in", "0"]), ("res", "R1", "1k", ["in", "out"]), ("cap", "C1", "1u", ["out", "0"])], &[".ac dec 20 10 1Meg"]);
        let a = voltage::work::work(&s, "rc", None, &AtomicBool::new(false));
        assert!(!a.faults.is_empty() && !a.plots.is_empty(), "{:?}", a.faults);
        let r = simulation_report("rc", None, None, &a);
        assert!(r.headline().starts_with("Not done"), "{}", r.headline());
        assert!(r.summary.contains("Not all of it was worked out"), "{}", r.summary);
        let page = quarter_report::page::page(&r);
        let said = page.find("No source has a small signal").expect("the fault is in the report");
        assert!(said < page.find("<h2>Operating point</h2>").unwrap());
    }

    /// 5 V for 100 ns in 0.4 s, beside a sine of 1 kHz that takes 16000 points a run: more points than the runs share. On the
    /// shared ones, 20 us apart, the pulse was gone from the curves and from the workbook.
    #[test]
    fn a_short_pulse_of_a_long_stepped_run_is_in_the_report() {
        let parts = [("voltage", "V1", "PULSE(0 5 1m 10n 10n 100n 1)", ["in", "0"]), ("voltage", "V2", "SINE(0 1 1k)", ["b", "0"]), ("res", "R1", "{R}", ["in", "q"]), ("cap", "C1", "1n", ["q", "0"]), ("res", "R2", "1k", ["b", "0"])];
        let a = voltage::work::work(&drawn(&parts, &[".param R=1k", ".step param R list 1k 2k", ".tran 0.4"]), "pulse", None, &AtomicBool::new(false));
        assert!(a.faults.is_empty(), "{:?}", a.faults);
        let r = simulation_report("pulse", None, None, &a);
        for name in ["V(in) [R=1k]", "V(in) [R=2k]"] {
            let top = r.parts.iter().find_map(|p| match p { Part::Curve(c) if c.title == name => Some(c.y.iter().copied().fold(f64::MIN, f64::max)), _ => None }).unwrap();
            assert!((top - 5.).abs() < 1e-6, "{name}: {top}");
            let sheet = r.parts.iter().find_map(|p| match p { Part::Sheet(t) if t.title == "Transient" => Some(t), _ => None }).unwrap();
            let at = sheet.head.iter().position(|h| *h == format!("{name} (V)")).unwrap_or_else(|| panic!("{:?}", sheet.head));
            assert!(sheet.rows.iter().any(|w| matches!(w[at], Cell::Value(v, _) if (v - 5.).abs() < 1e-6)), "{name}");
        }
    }

    /// A net named 3.3V keeps its curve in the report and its limit over the steps. 5 V over 1 k and 1 k is 2.5 V, and
    /// over 1 k and 2 k 3.333 V: both under 3.6 V.
    #[test]
    fn a_rail_named_with_a_point_is_drawn_and_held() {
        let parts = [("voltage", "V1", "5", ["in", "0"]), ("res", "R1", "1k", ["in", "3.3V"]), ("res", "R2", "{R}", ["3.3V", "0"])];
        let s = drawn(&parts, &[".param R=1k", ".tran 1m"]);
        let a = voltage::work::work(&s, "rail", None, &AtomicBool::new(false));
        assert!(a.faults.is_empty(), "{:?}", a.faults);
        let r = simulation_report("rail", None, None, &a);
        assert!(r.parts.iter().any(|p| matches!(p, Part::Curve(c) if c.title == "V(3.3V)")));
        let s = drawn(&parts, &[".param R=1k", ".step param R list 1k 2k", ".tran 1m"]);
        let a = voltage::work::work(&s, "rail", None, &AtomicBool::new(false));
        assert!(a.faults.is_empty(), "{:?}", a.faults);
        let (limits, bad) = voltage::sim_check::read_lines("V(3.3V) max <= 3.6 V");
        assert!(bad.is_empty(), "{bad:?}");
        let v = voltage::sim_check::check(&a, &limits);
        assert_eq!(v.iter().map(|v| v.answer.word()).collect::<Vec<_>>(), ["PASS", "PASS"], "{v:?}");
    }
}
