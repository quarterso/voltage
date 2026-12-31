//! A [`Bench`] as a report: the page and the workbook of `quarter_report`, words for a terminal, and JSON.

use quarter_report::limits::range;
use quarter_report::{text, Cell, Curve, Part, Report, Source, Table, Verdict};
use serde_json::{json, Value};

use crate::bench::{accuracy_words, cycles, edge_time, gate, mask_test, part_words, phase, probe, rule, slowest, value, Answer, Bench, File, Kind, Row, Rule, What};

const HOW: &[&str] = &[
    "All measurements cover the whole capture, or the time that a limit names (from 20 us to 5 ms, by the time column of the file), except mean and RMS of a repeating waveform.",
    "Mean is a time average, with linear interpolation between samples. RMS is the time average of the squares of the samples (the trapezoid rule), so that broadband noise is not read low. Of a repeating waveform they cover its whole periods only, as a scope's cycle mean and cycle RMS do: a part of a period at either end would pull them off. The whole periods are given beside the value. A scope that is not set to a cycle shows the mean of its whole screen, which can be different.",
    "High and low level are the most common values in the upper and lower half of the waveform, like top and base on a scope. A waveform that does not settle has neither.",
    "Rise time is measured from 10 % to 90 % between those levels, on every complete edge. An upper limit is checked on the slowest edge, a lower limit on the fastest. Where it stays at one of them only, the highest or lowest value counts for the other. With fewer than two samples on an edge, only an upper bound is known. If the levels are not well above the noise, no edge is measured.",
    "Fall time is measured the same way, from 90 % to 10 %. A positive width goes from a rise to the next fall and a negative width from a fall to the next rise, both at 50 % of the way between the high and the low level. The table shows the mean of the widths.",
    "Overshoot is how far the waveform goes above its high level after a rise, and undershoot how far below its low level after a fall, up to the next edge and in percent of the way between the two levels. The table shows the largest. Its doubt is two ADC steps and how far the waveform still moves around the two levels. With fewer than two samples on the edge it is not known, since the peak can lie between two samples. Nor is it known when a waveform with fewer than three edges one way still moves at the end of the capture.",
    "A limit on every cycle, pulse or edge (worst cycle), on their mean or on their standard deviation (over n - 1) counts all complete ones in the capture, and the result says how many. An edge counts when it goes from under 35 % to over 65 % of the way. The doubt of an edge is what one ADC step is on its slope, and what a straight line between two samples can hide: up to one sample interval on an edge that is steeper than the samples. A standard deviation needs 10 values. Nothing passes when the waveform goes past the middle and does not reach the other level (a runt), nor a rise or fall time when an edge does not go all of the way between 10 % and 90 %. Overshoot counts only the runts that go up, and undershoot those that go down. Nothing passes either when a waveform with three or more edges one way stops repeating before the capture ends, except a rise or fall time on every edge, for each edge that is there has its time.",
    "A phase is taken for each cycle of the first channel, from its rise at 50 % to the rise of the second channel at 50 %, 360 degrees to one cycle. Above zero the second channel comes later. It is read on the turn that lies nearest to the middle of the limit. A channel with a rise too many or one that is missing (a cycle under 0.6 or over 1.5 of its usual one) has no phase.",
    "A mask test lays every edge or every period over the others at its middle, 50 % of the way between the levels, and holds it with the straight lines between its samples against each zone. It fails where the waveform is in a zone by more than its doubt: for the volts two ADC steps and the accuracy, for the time the doubt of the edge. Closer to a zone than that nothing passes, nor with fewer cycles than the limit asks for, each with all of the mask in the capture. What comes after the last rise is held too: with times in percent it has the length of the period before it, counts as no cycle, and nothing passes when the waveform comes to a zone there.",
    "The time between two edges is taken where each curve goes through the level that the line names, with linear interpolation between samples. Each edge of the first kind goes with the first edge of the second kind after it, all pairs are held, and the worst is shown with the time of its second edge. When the edges go opposite ways and the second comes before the first, the time is below zero. Of a dead time, every time in which both channels are on is below zero too, also at the start and at the end of the capture. Of any other time between two edges, both channels high says nothing.",
    "In rail order, clock start-up and reset release, 90 % (or the percent that the line names) is of the way from the low level of a channel to its settled level. For a rail that starts at 0 V that is 90 % of the settled level. A channel whose settled level the capture does not show, since it still goes up or rings at the end or came to its last ADC step only just before it, has no such time.",
    "Frequency, period and duty cycle need a repeating waveform: at least 1.5 periods with evenly spaced edges. An edge counts when it crosses from 35 % to 65 %, which rejects noise. A burst with several edges in each period gets no frequency, and its mean and RMS are of the whole capture.",
    "A few samples at the very start or end of a capture can be far from a waveform that repeats, such as what a scope kept from before its trigger. They are left out for the levels, the frequency, the mean and the RMS when they are fewer than 1 % of the samples, all in one place, alone in the upper or lower half of the span, when the rest covers a quarter of the span or more, and when the waveform repeats only without them. The notes then give their number. Max, min and peak to peak include them. A mean, an RMS or a level passes only when it also passes with them, and a limit on edges, cycles or masks does not pass.",
    "A scope stores voltages in ADC steps. A value within two steps of its limit, or a time within one sample of it, is reported as not checked. An edge with fewer than two samples has only an upper bound, the time between the samples around it. If the bound is not above an upper limit, the edge passes. If it is not above a lower limit, the edge fails. Otherwise it is not checked. If a waveform has too few values to find the step, such as a flat line, 2 % of its largest value is used in place of two steps.",
    "A waveform that reaches the ADC full scale may be clipped. A clipped waveform can fail a limit but never pass one. Clipping is detected when the file marks it, when the waveform covers all 256 codes of an 8-bit ADC, or when the file gives the volts per division. In all other files clipping is not detected. A waveform that stays flat at its highest or its lowest value there may be a clean signal or a clipped one, so a limit that it passed has a warning: look at the scope.",
];

/// What the doubt is made of, and what not.
fn doubt(b: &Bench) -> String {
    let open = "a wrong probe attenuation setting and peaks between samples are not included.";
    if b.accuracy > 0. {
        format!("The uncertainty includes the ADC steps and the scope and probe accuracy you entered, {} of the largest value on each channel, or of its peak to peak where that is measured and larger.{} Bandwidth, {open}", percent(b.accuracy), b.offset.map_or(String::new(), |(v, u)| format!(" {} are added on every channel in {u}, but not to a peak to peak, a dip, an overshoot or an amplitude, where an offset falls out. Of the mean and the RMS of 1000 samples or more on 8 or more different codes, half an ADC step is taken and not two: no sample is rounded by more than half a step, so neither is their mean, and the offset was given.", quarter_report::exact(v, u))))
    } else {
        format!("The uncertainty includes only the ADC steps. Scope and probe accuracy, bandwidth, {open} To include accuracy, add a line to the limits such as: accuracy 3 %")
    }
}

/// What a bandwidth limit is, for the report: its frequency, the kind and order of the filter, and what it applies to.
pub fn bandwidth_words(hz: f64) -> String {
    format!("{}, first-order low-pass (one pole, -3 dB at that frequency), on RMS and peak to peak only. It is worked out in two ways that differ when the bandwidth is not far under the sample rate; the higher value is shown and the difference is added to the doubt, so a limit between them is Not checked. The first {} time constants are left out while it settles.", quarter_report::text(hz, "Hz"), crate::measure::SETTLE)
}

fn percent(v: f64) -> String {
    format!("{} %", (v * 1e5).round() / 1e3)
}

fn remark(b: &Bench, r: &Row) -> String {
    let end = match r.ends { (false, false) => "", (true, false) => "It reaches the bottom of the ADC range, so it may go lower.", (false, true) => "It reaches the highest value of the converter, so it may go higher.", (true, true) => "It reaches the lowest and the highest value of the converter, so it may go further." };
    let given = if let Some(Ok(p)) = &r.probe { format!("Read through a current probe of {}, as set in the limits.", probe::words(p.volts)) } else if let Some(Err(why)) = &r.probe { why.clone() } else if r.given { format!("The unit {} was set in the limits. The file gives {}.", r.unit, if crate::scope::unit_differs(&b.files[r.file].notes, &r.channel).is_some() { "two different ones" } else { "none" }) } else { String::new() };
    let edge = |w: What, all: &[crate::measure::Edge], name: &str| slowest(all).filter(|_| b.files[r.file].timed && b.files[r.file].time_differs().is_none() && value(w, r, &b.files[r.file]).is_err() && r.ends == (false, false)).map_or(String::new(), |s| format!("{name} is {s}."));
    let (rise, fall) = (edge(What::Rise, &r.rises, "Rise"), edge(What::Fall, &r.cycles.falls, "Fall"));
    [r.why.as_str(), end, &given, &rise, &fall].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" ")
}

/// Which ends of a curve this limit rests on, the lowest and the highest: what lies beyond them could make its PASS wrong. A
/// highest value that was cut off is higher in truth, so a limit that asks for more than so much holds all the same.
fn rests_on(l: &quarter_report::limits::Limit) -> (bool, bool) {
    // The time between two edges is of levels that the limit names in volts.
    if l.what == edge_time::NAME {
        return (false, false);
    }
    match cycles::asked(l.what).map(|a| a.0).or_else(|| What::ALL.iter().copied().find(|w| w.name() == l.what)) {
        Some(What::Highest | What::HighLevel) => (false, l.most.is_some()),
        Some(What::Lowest | What::LowLevel) => (l.least.is_some(), false),
        Some(What::PeakToPeak) => (l.most.is_some(), l.most.is_some()),
        Some(What::Overshoot) => (false, true),
        Some(What::Undershoot) => (true, false),
        Some(What::Frequency | What::Period) => (false, false),
        _ => (true, true),
    }
}

/// The signals of a limit that passed which stay flat at an end that it rests on, and at which: see [`Row::flat`].
fn flat_ends(b: &Bench, v: &crate::bench::Verdict) -> Vec<(usize, (bool, bool))> {
    if v.answer != Answer::Held {
        return vec![];
    }
    let l = &b.limits.all[v.limit];
    let (low, high) = rests_on(l);
    // A value of a part of the time that lies away from the end has nothing to do with it.
    let level = [What::Highest, What::HighLevel, What::Lowest, What::LowLevel].iter().any(|w| w.name() == l.what);
    let part = level && b.gates.iter().any(|g| g.limit == v.limit);
    [v.row, v.other].into_iter().flatten().filter_map(|i| {
        let r = &b.rows[i];
        let m = r.measured.as_ref()?;
        let near = 0.5 * r.step + 1e-6 * (m.max - m.min);
        let away = |end: f64| part && v.value.is_some_and(|x| (x - end).abs() > near);
        let is = (low && r.flat.0 && !away(m.min), high && r.flat.1 && !away(m.max));
        (is != (false, false)).then_some((i, is))
    }).collect()
}

/// The warning on a signal that stays flat at its lowest or at its highest value, in words.
fn flat_words(channel: &str, ends: (bool, bool)) -> String {
    let (at, look) = match ends {
        (true, true) => ("highest and at its lowest value", "neither the top nor the bottom of the curve may be cut off at the edge of the screen"),
        (true, false) => ("lowest value", "the bottom of the curve must not be cut off at the edge of the screen"),
        _ => ("highest value", "the top of the curve must not be cut off at the edge of the screen"),
    };
    format!("{channel} stays flat at its {at}, and the file does not say where the range of the scope ends. Look at {channel} on the scope: {look}.")
}

/// What to look at on the scope before a PASS is trusted: a clean square wave and one that was cut off read the same. None when
/// there is nothing to look at.
pub fn look_at(b: &Bench, v: &crate::bench::Verdict) -> Option<String> {
    let all: Vec<String> = flat_ends(b, v).into_iter().map(|(i, ends)| flat_words(&b.rows[i].channel, ends)).collect();
    (!all.is_empty()).then(|| all.join(" "))
}

/// The same for each row, over all the limits that it passed.
fn look_at_rows(b: &Bench) -> std::collections::BTreeMap<usize, String> {
    flat_rows(b, b.verdicts.iter())
}

/// The same over these of its verdicts.
fn flat_rows<'a>(b: &Bench, of: impl Iterator<Item = &'a crate::bench::Verdict>) -> std::collections::BTreeMap<usize, String> {
    let mut all = std::collections::BTreeMap::new();
    for (i, (low, high)) in of.flat_map(|v| flat_ends(b, v)) {
        let e = all.entry(i).or_insert((false, false));
        *e = (e.0 || low, e.1 || high);
    }
    all.into_iter().map(|(i, ends)| (i, flat_words(&b.rows[i].channel, ends))).collect()
}

/// The same as lines for a page that holds several folders, or for the next app: the file, and what to look at. The power
/// budget is not in it, for neither shows it.
pub(crate) fn warnings(b: &Bench) -> Vec<(String, String)> {
    flat_rows(b, b.verdicts.iter().filter(|v| b.power_from.is_none_or(|p| v.limit < p))).into_iter().map(|(i, n)| (b.files[b.rows[i].file].name.clone(), n)).collect()
}

/// What was measured on one channel, with names and units, for a person.
pub fn facts(b: &Bench, row: usize) -> Vec<(&'static str, String)> {
    let r = &b.rows[row];
    let f = &b.files[r.file];
    let edge = |w: What, all: &[crate::measure::Edge]| slowest(all).filter(|_| f.timed && f.time_differs().is_none() && r.ends == (false, false)).map(|s| (w.name(), s));
    let edges = edge(What::Rise, &r.rises).into_iter().chain(edge(What::Fall, &r.cycles.falls));
    let one = |w: What| Some((w.name(), text(shown(w, value(w, r, f).ok()?, r), w.unit(&r.unit)) + &part_words(w, r, f)));
    // A width and an overshoot are of many, and say of how many.
    let many = |w: What| {
        let (n, mean, low, high, _) = cycles::told(w, r, f)?;
        let unit = w.unit(&r.unit);
        Some((w.name(), match n { 1 => text(mean, unit), _ if w == What::Overshoot || w == What::Undershoot => format!("{}, highest of {n}", text(high, unit)), _ => format!("{}, mean of {n}, {}", text(mean, unit), quarter_report::both(low, high, unit)) }))
    };
    let (single, each): (Vec<What>, Vec<What>) = What::ALL.iter().copied().filter(|w| !matches!(w, What::Rise | What::Fall)).partition(|w| !w.of_each());
    single.into_iter().filter_map(one).chain(edges).chain(each.into_iter().filter_map(many)).collect()
}

/// What a person reads: a level under a millionth of the span is 0. The JSON and the cells of the workbook keep the number.
fn shown(w: What, v: f64, r: &Row) -> f64 {
    match (&r.measured, w) {
        (Some(m), What::HighLevel | What::LowLevel) => crate::measure::shown_level(v, m.min, m.max),
        _ => v,
    }
}

pub fn summary(b: &Bench) -> String {
    let n = |n: usize, one: &str, many: &str| if n == 1 { format!("1 {one}") } else { format!("{n} {many}") };
    let mut s = format!("{} read, {}", n(b.files.len() - b.refused(), "file", "files"), n(b.rows.len(), "channel", "channels"));
    if !b.limits.all.is_empty() {
        s += &format!(", {}", n(b.limits.all.len(), "limit", "limits"));
    }
    if b.refused() > 0 {
        s += &format!(", {} not read", n(b.refused(), "file", "files"));
    }
    s += ".";
    if b.twins() > 0 {
        s += &format!(" {} of the files are duplicates.", b.twins());
    }
    s
}

/// What stands above everything: the worst first, and below it what was read, how many checks passed and what the
/// doubt is made of. `unread` says that the limits themselves could not be read.
pub fn line(b: &Bench, unread: bool) -> (String, String) {
    if unread {
        return ("Nothing checked. The limits could not be read, see the message beside them.".into(), summary(b));
    }
    let r = Report { verdicts: verdicts(b).into_iter().map(|v| v.1).collect(), not_read: not_read(b), only_unread: true, lines_unread: b.unread.clone(), ..Report::default() };
    if b.verdicts.is_empty() && b.unread.is_empty() {
        return (r.score(), summary(b));
    }
    let passed = r.verdicts.iter().filter(|v| v.answer == Answer::Held).count();
    let of = if b.accuracy > 0. { format!("ADC steps and {} scope and probe accuracy", accuracy_words(b.accuracy, b.offset)) } else { "ADC steps only, scope and probe accuracy not included".into() };
    let worst = r.worst_margin_line();
    (format!("{}.", r.headline().trim_end_matches('.')), format!("{} Checks: {passed} passed, {} failed, {} not checked. Uncertainty: {of}.{}{}", summary(b), b.crossed(), b.open(), if b.rule == Rule::Simple { " Decision rule: simple." } else { "" }, if worst.is_empty() { String::new() } else { format!(" {worst}") }))
}

fn not_read(b: &Bench) -> Vec<String> {
    let unnamed = b.unnamed().into_iter().map(|n| format!("{n}: not named .csv or .tsv, so it was not read. If it is a capture, rename it to end in .csv."));
    b.files.iter().filter_map(|f| f.refused.as_ref().map(|e| format!("{}: {e}.", f.name))).chain(unnamed).chain(list_not_read(b)).collect()
}

/// What to do about a list of limits that was not read for its name.
pub fn list_not_read(b: &Bench) -> Option<String> {
    let limits = crate::bench::LIMITS;
    b.list_not_read().map(|n| format!("{n}: no limit in it was checked, because the file with the limits is called {limits}. Rename it, or name it with --limits."))
}

/// Every answer, in the order of the limits, with the row it belongs to.
/// A measurement as the window and the report name it: with the requirement it checks, when the limits name one.
pub fn named(l: &quarter_report::limits::Limit) -> String {
    // A limit for a part of the time says which: "Max from 20 us to 5 ms".
    let what = edges(l).or_else(|| gate::words(&l.text).map(|w| format!("{} {w}", l.what))).unwrap_or_else(|| l.what.to_string());
    match &l.requirement {
        Some(r) => format!("{what} ({r})"),
        None => what,
    }
}

/// The two edges of a limit of the time between them, the two channels of a phase, or the file of a mask. None for any other limit.
fn edges(l: &quarter_report::limits::Limit) -> Option<String> {
    match l.what {
        edge_time::NAME => edge_time::words(&l.text),
        phase::NAME => phase::words(&l.text),
        mask_test::NAME => mask_test::words(&l.text),
        _ => None,
    }
}

pub fn verdicts(b: &Bench) -> Vec<(Option<usize>, Verdict)> {
    b.verdicts.iter().map(|v| {
        let l = &b.limits.all[v.limit];
        let place = vec![v.file.map_or_else(|| l.file.clone().unwrap_or_default(), |f| b.files[f].name.clone()), v.row.map_or_else(|| l.of.clone(), |r| b.rows[r].channel.clone())];
        (v.row, Verdict { place, what: named(l), value: v.value, found: v.found.clone(), least: l.least, most: l.most, unit: l.unit.clone(), answer: v.answer.clone() })
    }).collect()
}

/// See [`File::time_known`].
fn time_known(f: &File) -> bool {
    f.time_known()
}

/// A time of this file, to a tenth of the time between its samples. Where the samples beside it are far closer together than most,
/// to a tenth of the time between those.
fn moment(t: f64, f: &File) -> String {
    let n = f.time.len();
    let mean = if n > 1 { (f.time[n - 1] - f.time[0]).abs() / (n - 1) as f64 } else { 0. };
    let i = f.time.partition_point(|x| *x <= t);
    let near = f.time[i.saturating_sub(2)..(i + 2).min(n)].windows(2).map(|w| w[1] - w[0]).filter(|d| *d > 0.).fold(mean, f64::min);
    let step = if near * 10. < mean { near } else { mean };
    if !(step > 0. && step.is_finite()) {
        return quarter_report::exact(t, "s");
    }
    // Times since 1970 are exact to a quarter of a microsecond only, so a step of 1 ms can come out a hair short.
    let tenth = (step.log10() + 1e-5).floor() as i32 - 1;
    // `exact` writes nine digits at the most. A large time stamp needs more, or all of its samples would read the same.
    if t.abs() >= 10f64.powi(tenth + 9) {
        return format!("{t:.places$} s", places = usize::try_from(-tenth).unwrap_or(0));
    }
    let grain = 10f64.powi(tenth);
    // Adding 0 makes a zero below zero a plain one.
    quarter_report::exact((t / grain).round() * grain + 0., "s")
}

/// Where an answer was read, in words: "5.00 ms", or "1.90 ms on 3V3 and 4.90 ms on 1V8". None when it is of the whole curve,
/// was not measured, or the time of the file is not known for sure.
pub fn place(b: &Bench, v: &crate::bench::Verdict) -> Option<String> {
    let f = &b.files[b.rows[v.row.or(v.other)?].file];
    if !time_known(f) {
        return None;
    }
    let one = moment(*v.at.first()?, f);
    let two = v.at.get(1).map(|t| moment(*t, f));
    let name = |r: usize| &b.rows[r].channel;
    // A time between edges is below zero when the second edge came first, and also when both are on: there the places are
    // where that begins and ends.
    let both_on = b.limits.all[v.limit].what == edge_time::NAME && v.value.is_some_and(|x| x < 0.) && v.at.get(1).is_some_and(|end| *end > v.at[0]);
    Some(match (two, v.row, v.other) {
        (Some(two), Some(r), Some(o)) if both_on => format!("{one} to {two}, while {} and {} are both on", name(o), name(r)),
        (Some(two), Some(r), Some(o)) => format!("{one} on {} and {two} on {}", name(o), name(r)),
        (Some(two), ..) => format!("{one} and {two}"),
        (None, None, Some(o)) => format!("{one} on {} in {}", name(o), f.name),
        (None, ..) => one,
    })
}

/// The same as a sentence, for the window: where the answer was read, or why there is no one place.
pub fn place_says(b: &Bench, v: &crate::bench::Verdict) -> String {
    if let Some(p) = place(b, v) {
        // Only a rail of the power budget has a place and no row. It is held by a mean, which no one sample decided.
        if v.row.is_none() {
            return format!("The value is a mean. The sample furthest from the planned voltage is at {p}.");
        }
        return format!("{} {p}.", if matches!(v.answer, Answer::NotChecked(_)) { "Read at" } else { "Decided at" });
    }
    if !v.at.is_empty() {
        let what = if v.row.is_none() { "The value is a mean. The cursor is on the sample furthest from the planned voltage." } else { "The cursor is at the place." };
        return format!("{what} The time of this file is not certain, so it is not given here.");
    }
    if v.value.is_none() && v.found.is_empty() {
        return "Nothing was measured for this limit. The result says why.".into();
    }
    no_place(b, v)
}

/// Why a value that was measured has no one place.
fn no_place(b: &Bench, v: &crate::bench::Verdict) -> String {
    let l = &b.limits.all[v.limit];
    let is = |w: What| l.what == w.name();
    // A rail that never left its settled level that way, or a clock, whose amplitude is of the half in which it has settled.
    match b.rails.iter().find(|r| r.limit == v.limit).map(|r| r.kind) {
        Some(Kind::Dip) => return "No dip was found after the load step, so there is no place to show.".into(),
        Some(Kind::Overshoot) => return "No overshoot was found after the load step, so there is no place to show.".into(),
        Some(Kind::Amplitude) => return "This is of the settled clock in the second half of the capture, so there is no one place.".into(),
        _ => {}
    }
    if b.power_from.is_some_and(|p| v.limit >= p) {
        return "This is a value of the power budget: a mean, a sum or a meter reading, so there is no one place.".into();
    }
    if l.what == mask_test::NAME {
        return "The mask has no hit, so there is no place to show.".into();
    }
    if b.bandwidth > 0. && (is(What::Rms) || is(What::PeakToPeak)) {
        return "This was measured through the bandwidth limit, not on single samples of the file, so there is no one place.".into();
    }
    let time = gate::words(&l.text);
    // Of a waveform that repeats these are taken over its whole periods: see `measure::Measured::whole_from`.
    let periods = v.row.and_then(|r| b.rows[r].measured.as_ref()).is_some_and(|m| m.whole_from.is_some());
    if time.is_none() && periods && [What::Mean, What::Rms, What::Frequency, What::Period, What::Duty].into_iter().any(is) {
        return "This is over the whole periods of the waveform, not all of the capture, so there is no one place.".into();
    }
    // The place of these is a sample. They have none only when all samples are the same.
    if is(What::Highest) || is(What::Lowest) || is(What::PeakToPeak) {
        return format!("Every value{} is the same, so there is no one place.", time.map_or(String::new(), |w| format!(" {w}")));
    }
    match time {
        Some(w) => format!("This is over the whole time {w}, so there is no one place."),
        None => "This is over the whole capture, so there is no one place.".into(),
    }
}

pub fn measurements(b: &Bench) -> Table {
    let mut head: Vec<String> = ["File", "Channel", "Unit", "Samples", "ADC step"].map(String::from).into();
    head.extend(What::ALL.iter().map(|w| match w.unit("") { "" => w.name().into(), u => format!("{} ({u})", w.name()) }));
    head.push("Notes".into());
    let mut rows = vec![];
    let look = look_at_rows(b);
    for (i, f) in b.files.iter().enumerate() {
        for (at, r) in b.rows.iter().enumerate().filter(|(_, r)| r.file == i) {
            let mut row: Vec<Cell> = vec![f.name.as_str().into(), r.channel.as_str().into(), r.unit.as_str().into(), Cell::Value(r.samples.len() as f64, ""), if r.step > 0. { Cell::Value(r.step, "") } else { Cell::Empty }];
            row.extend(What::ALL.iter().map(|w| value(*w, r, f).map_or(Cell::Empty, |v| Cell::Value(v, ""))));
            // Its number stands in a cell of its own, so what it is of stands here.
            let over = [What::Mean, What::Rms].into_iter().filter(|w| value(*w, r, f).is_ok()).map(|w| (w.name(), part_words(w, r, f))).filter(|(_, p)| !p.is_empty()).map(|(name, p)| format!("{name}{}.", p.replacen(',', " is", 1))).collect::<Vec<_>>().join(" ");
            row.push([remark(b, r), over].into_iter().chain(look.get(&at).cloned()).chain(f.notes.iter().cloned()).filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" ").into());
            rows.push(row);
        }
    }
    Table { title: "Measurements".into(), head, rows }
}

/// What repeats on every channel: how many cycles, pulses or edges were counted, with their mean, lowest, highest and standard
/// deviation. What could not be counted is not in it.
pub fn cycle_table(b: &Bench) -> Table {
    let mut rows = vec![];
    for r in &b.rows {
        let f = &b.files[r.file];
        for w in cycles::OF_CYCLES {
            let Some((n, mean, low, high, dev)) = cycles::told(w, r, f) else { continue };
            // Each of these has a unit of its own, whatever the channel is in.
            let unit = w.unit("");
            let v = |v: f64| Cell::Value(v, unit);
            rows.push(vec![f.name.as_str().into(), r.channel.as_str().into(), w.name().into(), unit.into(), Cell::Value(n as f64, ""), v(mean), v(low), v(high), dev.map_or(Cell::Empty, v)]);
        }
    }
    Table { title: "Cycles".into(), head: ["File", "Channel", "Measurement", "Unit", "Count", "Mean", "Min", "Max", "Std dev"].map(String::from).into(), rows }
}

/// The current of each rail of the power budget: its own, what the rails fed from it draw from it, and both, with the max.
pub fn power_table(b: &Bench) -> Table {
    let c = |v: Option<f64>| v.map_or(Cell::Empty, |v| Cell::Value(v, "A"));
    Table {
        title: "Power budget: current of each rail".into(),
        head: ["Rail", "Own current (A)", "Downstream current (A)", "Total current (A)", "Max (A)", "Note"].map(String::from).into(),
        rows: b.power_current.iter().map(|r| vec![r.rail.as_str().into(), c(r.own), c(r.downstream), c(r.total), Cell::Value(r.max, "A"), r.note.as_str().into()]).collect(),
    }
}

pub fn report(b: &Bench, company: &str) -> Report {
    report_with(b, company, &b.setup)
}

/// The report with the three lines as a person has them in front of them now, which the file may not have yet.
pub fn report_with(b: &Bench, company: &str, setup: &crate::bench::Setup) -> Report {
    let mut r = Report {
        title: if b.limits.title.is_empty() { b.files.first().filter(|_| b.alone).map_or(b.folder.clone(), |f| f.name.clone()) } else { b.limits.title.clone() },
        company: company.into(),
        made_by: format!("Voltage {}", env!("CARGO_PKG_VERSION")),
        date: quarter_report::today(),
        summary: summary(b),
        places: vec!["File".into(), "Channel".into()],
        verdicts: verdicts(b).into_iter().map(|v| v.1).collect(),
        margins: true,
        not_read: not_read(b),
        only_unread: true,
        aside: b.others.clone(),
        limits: b.limits.all.len(),
        how: HOW.iter().map(|h| h.to_string()).chain([doubt(b), b.rule.says().to_string()]).collect(),
        settings: setup.lines().into_iter().chain((b.accuracy > 0.).then(|| ("Accuracy".to_string(), accuracy_words(b.accuracy, b.offset)))).chain((b.rule == Rule::Simple).then(|| ("Decision rule".to_string(), "simple".to_string()))).chain((b.bandwidth > 0.).then(|| ("Bandwidth limit".to_string(), bandwidth_words(b.bandwidth)))).chain(b.probes.iter().map(|p| (format!("Current probe on {}{}", p.of, p.file.as_ref().map_or(String::new(), |f| format!(" in {f}"))), probe::words(p.volts)))).chain(b.units.iter().map(|u| (format!("Unit of {}{}", u.of, u.file.as_ref().map_or(String::new(), |f| format!(" in {f}"))), u.unit.to_string()))).collect(),
        sources: b.files.iter().filter(|f| !f.sha256.is_empty()).map(|f| Source { name: f.name.clone(), sha256: f.sha256.clone() }).collect(),
        last_word: "This report shows what the captures contain. Whether the circuit is acceptable is the engineer's decision.".into(),
        unproven: crate::proof::once(b.files.iter().filter(|f| f.refused.is_none()).filter_map(|f| f.unproven.as_ref())),
        ..Report::default()
    };
    r.parts.push(Part::Sheet(measurements(b)));
    let of_cycles = cycle_table(b);
    if !of_cycles.rows.is_empty() {
        r.parts.push(Part::Sheet(of_cycles));
    }
    if !b.power_current.is_empty() {
        r.parts.push(Part::Table(power_table(b)));
    }
    r.parts.push(Part::Head("Captures".into()));
    let look = look_at_rows(b);
    for (i, f) in b.files.iter().enumerate().filter(|(_, f)| f.refused.is_none()) {
        let n = f.time.len();
        let step = if n > 1 { (f.time[n - 1] - f.time[0]) / (n - 1) as f64 } else { 0. };
        let about = if f.timed { format!("{n} samples, {} apart, {} total", text(step, "s"), text(step * (n - 1) as f64, "s")) } else { format!("{n} samples, no time base") };
        r.parts.push(Part::Item { title: f.name.clone(), about, notes: f.notes.clone() });
        for (at, row) in b.rows.iter().enumerate().filter(|(_, r)| r.file == i) {
            let lines = b.verdicts.iter().filter(|v| v.row == Some(at)).map(|v| &b.limits.all[v.limit]).filter(|l| l.unit == row.unit && [What::Highest.name(), What::Lowest.name()].contains(&l.what)).flat_map(|l| [l.least, l.most]).flatten().collect();
            // A line over the whole curve that holds in a part of it only is told below the curve.
            let mut parts: Vec<String> = b.verdicts.iter().filter(|v| v.row == Some(at)).map(|v| &b.limits.all[v.limit]).filter_map(|l| Some(format!("The limit {} of {} holds only {}.", range(l.least, l.most, &l.unit), l.what.to_lowercase(), gate::words(&l.text)?))).collect();
            parts.insert(0, if row.why.is_empty() { remark(b, row) } else { format!("Not measured. {}", remark(b, row)) });
            parts.extend(look.get(&at).cloned());
            // Where each answer was read on this curve. A limit on two signals stands with the second one.
            let places = b.verdicts.iter().filter(|v| v.row.or(v.other) == Some(at)).filter_map(|v| {
                let l = &b.limits.all[v.limit];
                // The place of a rail of the power budget is not what decided it: see `place_says`.
                let far = if v.row.is_none() { ", the sample furthest from the planned voltage" } else { "" };
                Some((format!("Place, {} {}", named(l), range(l.least, l.most, &l.unit)), place(b, v)? + far))
            });
            r.parts.push(Part::Curve(Curve {
                title: row.channel.clone(),
                aside: if row.unit.is_empty() { "no unit in the file".into() } else if row.given { "unit set in the limits".into() } else if row.step > 0. { format!("ADC step {}", text(row.step, &row.unit)) } else { String::new() },
                x: f.time.clone(),
                y: row.samples.clone(),
                lines,
                facts: facts(b, at).into_iter().map(|(n, v)| (n.to_string(), v)).chain(places).collect(),
                note: parts.join(" ").trim().to_string(),
                plot: None,
            }));
        }
    }
    r
}

/// The measurement in words for a terminal, in small letters. A requirement id after it, `Max (PWR-001)`, is kept as it was
/// written: it is looked up by what it says.
fn lower_name(what: &str) -> String {
    // The names of the channels and the units in it stay as they were written.
    for (name, small) in [("Time from ", "time from "), ("Dead time from ", "dead time from "), ("Phase from ", "phase from "), ("Mask ", "mask ")] {
        if let Some(rest) = what.strip_prefix(name) {
            return format!("{small}{rest}");
        }
    }
    match what.split_once(" (") {
        Some((name, id)) => format!("{} ({id}", name.to_lowercase()),
        None => what.to_lowercase(),
    }
}

/// So many channels have all their numbers in the terminal. With more of them each has one line.
const IN_FULL: usize = 6;

/// What was measured, for somebody who has no limit yet, and how a limit is written.
fn measured(b: &Bench) -> String {
    let mut s = String::new();
    for (i, r) in b.rows.iter().enumerate() {
        let name = format!("{}, {}", b.files[r.file].name, r.channel);
        if !r.why.is_empty() {
            s += &format!("{name}: not measured. {}\n", r.why);
        } else if b.rows.len() > IN_FULL {
            s += &format!("{name}: {}\n", facts(b, i).into_iter().take(5).map(|(n, v)| format!("{} {v}", n.to_lowercase())).collect::<Vec<_>>().join(", "));
        } else {
            s += &format!("{name}\n");
            facts(b, i).into_iter().for_each(|(n, v)| s += &format!("  {n:<16}{v}\n"));
        }
    }
    if b.rows.len() > IN_FULL {
        s += "Only the first numbers of each channel stand here. All of them: --json, or --to TABLE.xlsx.\n";
    }
    if let Some(r) = b.rows.iter().find(|r| r.why.is_empty()) {
        s += &format!("Nothing was checked. To check a value, write a limit in {} beside the {}, one on each line, with your own number: {} max <= NUMBER {}\n", crate::bench::LIMITS, if b.alone { "capture" } else { "captures" }, r.channel, if r.unit.is_empty() { "V" } else { r.unit.as_str() });
        if r.unit.is_empty() {
            s += &format!("The file gives no unit for {0}, so the list has to say it too, with the unit that it really has: {0} unit V\n", r.channel);
        }
    }
    s
}

pub fn words(b: &Bench) -> String {
    let r = report(b, "");
    let (first, second) = line(b, false);
    let mut s = format!("{first}\n{second}\n");
    if b.unheld() && b.unread.is_empty() {
        s += &measured(b);
    }
    for v in r.sorted() {
        let tag = match v.answer { Answer::Crossed => "[FAIL]       ", Answer::NotChecked(_) => "[not checked]", Answer::Held => "[PASS]       " };
        let found = if v.found.is_empty() { String::new() } else { format!(" is {},", v.found) };
        s += format!("{tag} {} {}{found} limit {}. {}", v.place.join(" "), lower_name(&v.what), range(v.least, v.most, &v.unit), v.answer.why()).trim_end();
        s += "\n";
    }
    r.not_read.iter().for_each(|n| s += &format!("[not read]    {n}\n"));
    b.files.iter().for_each(|f| f.notes.iter().for_each(|n| s += &format!("[note]        {}: {n}\n", f.name)));
    look_at_rows(b).into_iter().for_each(|(i, n)| s += &format!("[note]        {}: {n}\n", b.files[b.rows[i].file].name));
    if !b.others.is_empty() {
        s += &format!("Not used, because they are not CSV or TSV files: {}.\n", b.others.join(", "));
    }
    s
}

pub fn json(b: &Bench) -> Value {
    let rows: Vec<Value> = b.rows.iter().map(|r| {
        let f = &b.files[r.file];
        let values: serde_json::Map<String, Value> = What::ALL.iter().filter_map(|w| Some((w.key().to_string(), json!(value(*w, r, f).ok()?)))).collect();
        let edges = |all: &[crate::measure::Edge]| all.iter().map(|e| json!({"time": e.time, "samples_on_it": e.on, "shorter_than": e.under})).collect::<Vec<Value>>();
        let of_cycles: serde_json::Map<String, Value> = cycles::OF_CYCLES.iter().filter_map(|w| cycles::told(*w, r, f).map(|(n, mean, low, high, dev)| (w.key().to_string(), json!({"count": n, "mean": mean, "lowest": low, "highest": high, "standard_deviation": dev})))).collect();
        json!({"file": f.name, "channel": r.channel, "unit": r.unit, "unit_given": r.given, "probe_volts_per_ampere": r.probe.as_ref().and_then(|p| p.as_ref().ok()).map(|p| p.volts), "samples": r.samples.len(), "step": r.step, "measured": values, "rises": edges(&r.rises), "falls": edges(&r.cycles.falls), "cycles": of_cycles, "whole_periods": r.measured.as_ref().and_then(|m| m.over()).map(|(n, from)| json!({"count": n, "from_s": f.time_known().then_some(from)})), "left_out": r.measured.and_then(|m| m.left_out).map(|o| json!({"samples": o.samples, "at": if o.at_start { "start" } else { "end" }})), "reaches_the_end": {"lowest": r.ends.0, "highest": r.ends.1}, "why_not": r.why})
    }).collect();
    // Where the value was read, in seconds of the time column. Null when there is a place and the time of the file is not certain.
    let at_s = |v: &crate::bench::Verdict| (v.at.is_empty() || v.row.or(v.other).is_some_and(|r| time_known(&b.files[b.rows[r].file]))).then(|| v.at.clone());
    // The second signal by its names, and not by its number: an answer that is cut short has other numbers.
    let other = |v: &crate::bench::Verdict| v.other.map(|r| json!({"file": b.files[b.rows[r].file].name, "channel": b.rows[r].channel}));
    let limits: Vec<Value> = b.verdicts.iter().zip(verdicts(b)).map(|(v, (_, x))| json!({"limit": b.limits.all[v.limit].text, "file": x.place[0], "channel": x.place[1], "what": x.what, "value": x.value, "found": x.found, "margin": x.margin().map(|m| json!({"amount": m.amount, "percent": m.percent})), "least": x.least, "most": x.most, "unit": x.unit, "doubt": v.doubt, "inside_the_doubt": v.found.ends_with(rule::NOTE), "verdict": x.answer.word(), "why": x.answer.why(), "warning": look_at(b, v), "at_s": at_s(v), "other": other(v)})).collect();
    let all = Report { verdicts: verdicts(b).into_iter().map(|v| v.1).collect(), ..Report::default() };
    let worst_margin = all.worst_margin().and_then(|v| Some(json!({"file": v.place[0], "channel": v.place[1], "what": v.what, "amount": v.margin()?.amount, "percent": v.margin()?.percent, "unit": v.unit})));
    json!({"made_by": format!("Voltage {}", env!("CARGO_PKG_VERSION")), "bandwidth_hz": (b.bandwidth > 0.).then_some(b.bandwidth), "folder": b.folder, "files": b.files.iter().map(|f| json!({"name": f.name, "sha256": f.sha256, "not_read": f.refused, "notes": f.notes})).collect::<Vec<_>>(), "channels": rows, "limits": limits, "not_tables": b.others, "accuracy": b.accuracy, "accuracy_offset": b.offset.map(|(v, u)| json!({"amount": v, "unit": u})), "rule": b.rule.word(), "setup": {"equipment": b.setup.equipment, "operator": b.setup.operator, "unit": b.setup.unit}, "power": b.power_current.iter().map(|r| json!({"rail": r.rail, "own_current": r.own, "downstream_current": r.downstream, "total_current": r.total, "max_current": r.max, "why_not": r.note})).collect::<Vec<_>>(), "worst_margin": worst_margin, "exit_code": b.exit()})
}

/// Who a unit is, beyond the name of its folder. A retest of the same board has the same serial, and is no second unit.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct UnitId {
    /// The folder's name when there is none.
    pub name: Option<String>,
    /// The board design, such as "flight-computer". A serial is unique only inside one product.
    pub product: Option<String>,
    pub serial: Option<String>,
    /// Of the design: "B".
    pub revision: Option<String>,
    /// Under what it was measured: "25 C, 5.0 V in".
    pub condition: Option<String>,
}

/// What a folder of one unit hands to Entropy: every limit as Voltage held it, with its verdict and its doubt. Entropy reports
/// these verdicts and never works them out again. The limits have to be the `limits.txt` beside the captures, so that
/// Entropy can sum them again.
pub fn handover(b: &Bench, folder: &std::path::Path, id: &UnitId) -> Result<quarter_link::handover::Handover, String> {
    use quarter_link::handover::{file_sums, Capture, Handover, Row as Fact, Skipped, Source, Verdict as Said};
    if !b.unread.is_empty() {
        return Err("Some lines of the limits could not be read, so nothing is handed over.".into());
    }
    let limits = folder.join(crate::bench::LIMITS);
    if !limits.is_file() {
        return Err(format!("A handover needs the limits beside the captures, in {}, so that Entropy can check them again. Nothing was handed over.", crate::bench::LIMITS));
    }
    if b.limits.all.is_empty() {
        return Err(format!("{} has no limits, so there is nothing to hand over.", crate::bench::LIMITS));
    }
    if let Some(why) = several_boards(b, folder) {
        return Err(why);
    }
    let sums = |name: &str| file_sums(&folder.join(name));
    let mut sources = vec![];
    let (sha256, sha256_lf) = sums(crate::bench::LIMITS)?;
    sources.push(Source { path: crate::bench::LIMITS.into(), sha256, sha256_lf });
    let (mut skipped, mut captures) = (vec![], vec![]);
    for f in &b.files {
        let at = folder.join(&f.name);
        if at.is_dir() {
            skipped.push(Skipped { path: format!("{}/", f.name), sha256: None, why: f.refused.clone().unwrap_or_default() });
            continue;
        }
        let (raw, lf) = sums(&f.name)?;
        // What was measured is what is handed over: a file changed in between is measured again.
        if !f.sha256.is_empty() && raw != f.sha256 {
            return Err(format!("{} changed while it was measured. Run the bench again.", f.name));
        }
        match &f.refused {
            Some(why) => skipped.push(Skipped { path: f.name.clone(), sha256: Some(raw), why: why.clone() }),
            None => {
                sources.push(Source { path: f.name.clone(), sha256: raw, sha256_lf: lf });
                let n = f.time.len();
                let every = (f.timed && f.time_differs().is_none() && n > 1).then(|| (f.time[n - 1] - f.time[0]) / (n - 1) as f64);
                captures.push(Capture { path: f.name.clone(), samples: n as u64, interval: every });
            }
        }
    }
    for (name, why) in b.power_from.map(|_| (crate::power::RAILS, "the power budget is not handed over yet")).into_iter().chain(b.power_lab.as_ref().map(|(n, _)| (n.as_str(), "the lab table of the power budget"))).chain(b.masks.iter().map(|m| (m.0.as_str(), "a mask of the limits"))).chain((!b.math_text.is_empty()).then_some((crate::bench::math::MATH, "the channels of math"))) {
        skipped.push(Skipped { path: name.into(), sha256: Some(sums(name)?.0), why: why.into() });
    }
    for o in &b.others {
        let (path, sha256) = match o.strip_suffix('/') {
            Some(_) => (o.clone(), None),
            None => (o.clone(), Some(sums(o)?.0)),
        };
        skipped.push(Skipped { path, sha256, why: "not a CSV or TSV file".into() });
    }
    // The power budget is not handed over yet: Entropy sums limits.txt again, and rails.txt is no part of that.
    let rows: Vec<Fact> = b.verdicts.iter().filter(|v| b.power_from.is_none_or(|p| v.limit < p)).map(|v| {
        let l = &b.limits.all[v.limit];
        let row = v.row.map(|r| &b.rows[r]);
        let from = v.file.map_or(String::new(), |f| b.files[f].name.clone());
        let channel = row.map_or(l.of.clone(), |r| r.channel.clone());
        // The limit names the signal. One that asks every channel names each by its file and its channel.
        let signal = if l.of.contains('*') && row.is_some() {
            format!("{from}: {channel}")
        } else {
            l.file.as_ref().map_or(l.of.clone(), |f| format!("{f}: {}", l.of))
        };
        let what = What::ALL.iter().copied().find(|w| w.name() == l.what);
        let mut flags = vec![];
        if row.is_some_and(|r| r.given) {
            flags.push("unit-given".to_string());
        }
        if v.seen {
            flags.push("seen-part".into());
        }
        // Version 1 does not know this one, and a reader takes a row with a flag that it does not know for not checked.
        if v.found.ends_with(rule::NOTE) {
            flags.push("inside-doubt".into());
        }
        let many = |r: &Row| match what { Some(What::Rise) => r.rises.len() > 1, Some(What::Fall) => r.cycles.falls.len() > 1, Some(w) => w.of_each() && r.cycles.edges.len() > 2, None => false };
        if v.value.is_some() && row.is_some_and(many) {
            flags.push("worst-edge".into());
        }
        let verdict = match v.answer { Answer::Held => Said::Held, Answer::Crossed => Said::Crossed, Answer::NotChecked(_) => Said::NotChecked };
        Fact { signal, quantity: edges(l).unwrap_or_else(|| {
            let name = what.map_or_else(|| l.what.to_lowercase(), |w| w.key().to_string());
            gate::words(&l.text).map_or(name.clone(), |t| format!("{name} {t}"))
        }), channel, from, verdict, value: v.value, unit: l.unit.clone(), low: l.least, high: l.most, doubt: v.doubt, flags, why: v.answer.why().into(), requirement: l.requirement.clone() }
    }).collect();
    let notes = b.files.iter().flat_map(|f| f.notes.iter().map(|n| (f.name.clone(), n.clone()))).chain(warnings(b).into_iter().map(|(f, w)| (f, format!("{}{w}", quarter_link::handover::WARNING)))).collect();
    // In the order the file keeps them, so that what is handed over and what is written are the same.
    sources.sort_by(|a, b| a.path.cmp(&b.path));
    skipped.sort_by(|a, b| a.path.cmp(&b.path));
    let mut rows: Vec<Fact> = rows;
    rows.sort_by(|a, b| (&a.signal, &a.quantity, &a.from, &a.channel).cmp(&(&b.signal, &b.quantity, &b.from, &b.channel)));
    let name = id.name.clone().or_else(|| folder.file_name().map(|n| n.to_string_lossy().into_owned()));
    Ok(Handover {
        what: "measured".into(),
        by: format!("Voltage {}", env!("CARGO_PKG_VERSION")),
        for_app: "Entropy".into(),
        unit_name: name,
        product: id.product.clone(),
        serial: id.serial.clone(),
        revision: id.revision.clone(),
        condition: id.condition.clone(),
        sources,
        skipped,
        captures,
        rows,
        notes,
    })
}

/// Why this folder looks like more than one board, if it does. One handover is one board: Entropy counts it once, so the
/// captures of two boards in one folder would make one unit of them. Folders inside it with captures of their own, or
/// file names that name two boards or serials ("board-01_rail.csv", "SN-0004 rail.csv"), say so.
pub fn several_boards(b: &Bench, folder: &std::path::Path) -> Option<String> {
    let captures = |d: &std::path::Path| std::fs::read_dir(d).into_iter().flatten().flatten().any(|e| {
        let n = e.file_name().to_string_lossy().to_lowercase();
        e.path().is_file() && (n.ends_with(".csv") || n.ends_with(".tsv"))
    });
    let inner: Vec<String> = std::fs::read_dir(folder).into_iter().flatten().flatten().filter(|e| e.path().is_dir() && captures(&e.path())).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    if !inner.is_empty() {
        return Some(format!("This folder holds other folders with captures ({}). One handover is one board: hand over each board from its own folder.", inner.join(", ")));
    }
    let mut named: Vec<String> = b.files.iter().filter_map(|f| board_in(&f.name)).collect();
    named.sort();
    named.dedup();
    (named.len() > 1).then(|| format!("The captures name {} boards: {}. One handover is one board: put each board's captures in a folder of its own, then hand over each folder.", named.len(), named.join(", ")))
}

/// "board-01" in "board-01_rail.csv", "SN-0004" in "SN-0004 rail.csv": a board or serial that a file's name gives.
fn board_in(name: &str) -> Option<String> {
    let lower = name.to_lowercase();
    for tag in ["board", "unit", "sn", "serial"] {
        let mut from = 0;
        while let Some(at) = lower[from..].find(tag).map(|i| i + from) {
            let before = lower[..at].chars().last();
            let rest = &lower[at + tag.len()..];
            let digits: String = rest.trim_start_matches(['-', '_', ' ', '#']).chars().take_while(char::is_ascii_digit).collect();
            if !digits.is_empty() && before.is_none_or(|c| !c.is_ascii_alphanumeric()) {
                // "board-01" and "board_1" are one board.
                return Some(format!("{tag}-{}", digits.parse::<u64>().map_or(digits.clone(), |n| n.to_string())));
            }
            from = at + tag.len();
        }
    }
    None
}

/// Writes `FOLDER/measured.quarter.txt` as `quarter result 1`, with the commit of this build. The path, and whether it
/// changed.
pub fn hand_over(b: &Bench, folder: &std::path::Path, id: &UnitId) -> Result<(std::path::PathBuf, bool), String> {
    write_handover(&handover(b, folder, id)?, folder)
}

/// The second half of [`hand_over`]: only the writing, for a window that can still be stopped before it.
pub fn write_handover(h: &quarter_link::handover::Handover, folder: &std::path::Path) -> Result<(std::path::PathBuf, bool), String> {
    let at = quarter_link::handover::place(folder, "measured");
    let wrote = quarter_link::handover::write_result(&at, h, option_env!("QUARTER_COMMIT").unwrap_or(""))?;
    Ok((at, wrote))
}
