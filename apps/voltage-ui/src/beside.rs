//! A good capture under the one that is shown: "This one is good" marks it, and every capture that is clicked after that, also
//! in a different folder, has it below its own curve, dashed and lined up. One line says where the two differ most, a second one
//! has the warnings, and the rest is under "Details". `voltage::beside` does the calculation, away from the window. Nothing here
//! is a verdict.
//!
//! The capture that is shown keeps its own time, so its cursors, its limits and its report stay as they are. The good one is
//! moved. It is kept by the window and not by the page of a folder, with the unit and the current probe that its limits gave it.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use gpui::{AnyElement, Context, Div, Entity, Role, SharedString, Stateful, div, prelude::*, px};
use quarter_kit::chart::{Curve, INKS};
use quarter_kit::input::{Input, InputEvent};
use quarter_kit::work::{Job, Signal, run};
use quarter_kit::{FollowsFocus, Kind, button, c, choice, icon_button, tip};
use quarter_report::{door, exact, gaps};
use voltage::bench::{Bench, Row};
use voltage::beside::{How, Lay, Said, compare, usable};
use voltage::{against, csv, scope};

use super::{READ_AGAIN, shortened};
use crate::state::Volt;

/// How the good one can be laid under the other.
const WAYS: &[(&str, &str)] = &[("edge", "First edge"), ("times", "Times in the files"), ("hand", "By hand")];
/// The chart draws a curve with more samples from the lowest and the highest of every few. Those are further apart than its
/// samples, so each of them would read as a gap. Such a curve is drawn as one line.
const CUT_UP_TO: usize = 240_000;

/// The end of the message when a capture was not marked, and the begin of the one when the good one is gone.
const NOT_MARKED: &str = "so it was not marked as the good one.";
const NO_MORE: &str = "Comparing stopped.";

/// Whether a message gives the reason why a capture was not marked as the good one, or why comparing stopped.
pub(super) fn says_why(text: &str) -> bool {
    text.contains(NOT_MARKED) || text.starts_with(NO_MORE)
}

/// The capture that a person marked, as the page showed it then.
#[derive(Clone)]
struct Good {
    path: PathBuf,
    /// Its folder and its file: one folder per board is the usual way.
    name: String,
    sha: String,
    /// The units and the current probes that its own page had then, see [`read_as`].
    read_as: String,
    /// This one file with its channels. It is never the bench of a page: that one is changed with every key in the limits, and
    /// all its samples would be copied for it.
    bench: Arc<Bench>,
}

/// What an answer is about. When any of it is different, the answer is an old one.
#[derive(Clone, PartialEq)]
struct Key {
    /// Which marking of a good one.
    mark: u64,
    file: PathBuf,
    sha: String,
    channel: String,
    /// The units and the current probes of the limits, which change what the samples mean.
    read_as: String,
    /// None when the time by hand cannot be read.
    lay: Option<Lay>,
}

/// What the calculation gives.
struct Out {
    said: Said,
    /// The place in the time of the capture that is shown.
    most: Option<f64>,
    first: Option<f64>,
    /// How much of the time is shown around such a place.
    around: f64,
    /// The sample interval of the finer one.
    step: f64,
    shift: f64,
    unit: String,
    /// The good curve on the time of the capture that is shown.
    x: Vec<f64>,
    y: Vec<f64>,
}

struct Found {
    out: Out,
    under: Curve,
}

/// Why there is no answer.
enum Why {
    /// The file of the good one is not the one that was marked.
    Gone(String),
    Not(String),
}

/// What the window keeps for it.
#[derive(Default)]
pub struct State {
    good: Option<Good>,
    /// Counts the markings.
    mark: u64,
    /// One of [`WAYS`]. None is the first.
    way: Option<&'static str>,
    /// The time by hand.
    hand: Option<Entity<Input>>,
    /// Whether the details of the answer are open.
    details: bool,
    /// The sample interval of the last answer, for the two buttons beside that box.
    step: f64,
    /// What the job or the answer is about.
    asked: Option<Key>,
    answer: Option<Result<Found, String>>,
    /// The view stays where it is when the answer comes: only the time by hand changed.
    stay: bool,
    marking: Option<Job>,
    job: Option<Job>,
    looking: Option<Job>,
    /// The good one is copied again, because the limits of its own page give it a different unit or probe.
    renewing: Option<Job>,
}

/// What the limits of a page say of the meaning of its samples.
fn read_as(b: &Bench) -> String {
    format!("{:?} {:?}", b.units, b.probes)
}

impl State {
    pub fn dress(&self, t: &quarter_shell::theme::Theme, cx: &mut Context<Volt>) {
        if let Some(i) = &self.hand {
            i.update(cx, |i, _| i.theme = t.clone());
        }
    }

    /// Whether a good one is marked.
    pub fn on(&self) -> bool {
        self.good.is_some()
    }

    /// How high the panel of the curve is: with a good one, the buttons and the answer come to it, and the details when they are
    /// open. In a low window it gets lower than that, so that the rows over it stay in sight.
    pub fn panel(&self) -> f32 {
        // Without an answer there are no details and no button that closes them. While one is on its way the height stays.
        let details = self.details && self.asked.is_some() && !matches!(self.answer, Some(Err(_)));
        match (self.on(), details) {
            (false, _) => 290.,
            (true, false) => 420.,
            (true, true) => 550.,
        }
    }
}

/// One file of a bench by itself, as the page has it: a current probe is in the samples already.
fn one(b: &Bench, file: usize) -> Bench {
    let rows = b.rows.iter().filter(|r| r.file == file).map(|r| Row { file: 0, probe: None, ..r.clone() }).collect();
    Bench { files: vec![b.files[file].clone()], rows, ..Bench::default() }
}

/// Whether a file is the one that was read, or what is the matter with it.
fn still(file: &Path, sha: &str, stop: &AtomicBool) -> Result<(), String> {
    match door::print(file, csv::LARGEST_CAPTURE, stop, &|_| {}) {
        Ok(p) if p.sha256 == sha => Ok(()),
        Ok(_) => Err("changed on disk".into()),
        Err(e) => Err(format!("can no longer be read ({})", e.trim_end_matches('.'))),
    }
}

/// One channel of both files.
fn calculate(good: &Bench, this: &Bench, channel: &str, lay: Lay, stop: &AtomicBool) -> Result<Out, String> {
    let all = compare(good, this, &How { channel: Some(channel.into()), lay, over: None }, stop)?;
    let Some(p) = all.pairs.first() else {
        return Err(all.open.first().map_or("the good one has no such channel".into(), |o| o.1.clone()));
    };
    let (g, h) = (&good.files[0], &this.files[0]);
    let step = [g, h].iter().filter_map(|f| gaps::usual_step(&f.time)).fold(f64::INFINITY, f64::min);
    let (x, y) = moved(&g.time, &good.rows[p.good_row].samples, all.laid.shift, (h.time[0], h.time[h.time.len() - 1]));
    Ok(Out { said: all.said(p), most: p.most.map(|m| m.at), first: p.first, around: 200. * all.laid.within, step, shift: all.laid.shift, unit: p.unit.clone(), x, y })
}

/// A curve `by` later, as far as the time from `from` to `to` goes. It ends on the straight line to its next sample outside, and
/// not at that sample: the axis stays that of the capture that is shown, also under a good one with few samples.
fn moved(x: &[f64], y: &[f64], by: f64, (from, to): (f64, f64)) -> (Vec<f64>, Vec<f64>) {
    let (a, z) = (x.partition_point(|t| t + by < from), x.partition_point(|t| t + by <= to));
    let most = gaps::longest_step(x);
    // Between sample `j - 1` and sample `j`, where neither a number nor a sample is missing.
    let edge = |j: usize, t: f64| -> Option<(f64, f64)> {
        let (i, step) = (j.checked_sub(1)?, x.get(j)? - x[j - 1]);
        let v = y[i] + (y[j] - y[i]) * (t - (x[i] + by)) / step;
        (v.is_finite() && step <= most).then_some((t, v))
    };
    let begin = edge(a, from).filter(|_| x[a] + by > from);
    let end = edge(z, to).filter(|_| x[z - 1] + by < to);
    let inside = x[a..z].iter().zip(&y[a..z]).filter(|(_, v)| v.is_finite()).map(|(t, v)| (t + by, *v));
    begin.into_iter().chain(inside).chain(end).unzip()
}

/// The samples of a curve that have a number, for the chart. It goes in a straight line over a cell without one, and with the
/// sample left out a stretch of them is a gap.
pub(super) fn seen(x: &Rc<Vec<f64>>, y: &[f64]) -> (Rc<Vec<f64>>, Rc<Vec<f64>>) {
    if y.iter().all(|v| v.is_finite()) {
        return (x.clone(), Rc::new(y.to_vec()));
    }
    let (x, y): (Vec<f64>, Vec<f64>) = x.iter().zip(y).filter(|(_, v)| v.is_finite()).map(|(t, v)| (*t, *v)).unzip();
    (Rc::new(x), Rc::new(y))
}

/// The longest step that is no gap: the rule of the bench, from the usual step.
fn longest(usual: f64) -> f64 {
    gaps::longest_step(&[0., usual])
}

/// A time for the box, which reads back as the same one to a hundredth of a sample.
fn typed(t: f64, step: f64) -> String {
    let short = exact(t, "s");
    if against::shift(&short).is_some_and(|v| (v - t).abs() <= 0.01 * step) { short } else { format!("{t} s") }
}

impl Volt {
    /// How a person wants the two lined up. None: the time by hand cannot be read.
    fn way(&self, cx: &gpui::App) -> Option<Lay> {
        match self.beside.way {
            Some("times") => Some(Lay::Times),
            Some("hand") => against::shift(self.beside.hand.as_ref()?.read(cx).text()).filter(|t| t.is_finite()).map(Lay::By),
            _ => Some(Lay::Edge { on: None, fall: false }),
        }
    }

    /// Whether a row of the page is of the good capture itself.
    fn is_good(&self, b: &Bench, row: usize) -> bool {
        let f = &b.files[b.rows[row].file];
        self.beside.good.as_ref().zip(self.captures.as_ref()).is_some_and(|(g, k)| g.sha == f.sha256 && g.path == k.folder.join(&f.name))
    }

    /// What is to be compared now: nothing without a good one, and nothing while the good one itself is shown.
    fn beside_key(&self, cx: &gpui::App) -> Option<Key> {
        self.beside.good.as_ref()?;
        let k = self.captures.as_ref()?;
        let (b, at) = (k.bench.as_ref()?, k.picked?);
        let row = b.rows.get(at)?;
        if self.is_good(b, at) {
            return None;
        }
        let f = &b.files[row.file];
        Some(Key { mark: self.beside.mark, file: k.folder.join(&f.name), sha: f.sha256.clone(), channel: row.channel.clone(), read_as: read_as(b), lay: self.way(cx) })
    }

    fn found(&self) -> Option<&Found> {
        self.beside.answer.as_ref()?.as_ref().ok()
    }

    /// Copies the good one again when its own page is open and gives it a different unit or current probe than when it was
    /// marked. True while that is not done: nothing is compared until then. Limits that cannot be read change nothing.
    fn renew_good(&mut self, cx: &mut Context<Self>) -> bool {
        let own = self.beside.good.as_ref().zip(self.captures.as_ref()).and_then(|(g, k)| {
            let b = k.bench.as_ref().filter(|_| k.bad.is_none())?;
            let file = b.files.iter().position(|f| f.sha256 == g.sha && k.folder.join(&f.name) == g.path)?;
            let now = read_as(b);
            let new = now != g.read_as;
            Some((b.clone(), file, now, new))
        });
        let Some((page, file, now, new)) = own else { return self.beside.renewing.is_some() };
        if !new {
            self.beside.renewing = None;
            return false;
        }
        let mark = self.beside.mark;
        run(self, |s| &mut s.beside.renewing, "Reading the good one again", cx, move |_: &Signal| Arc::new(one(&page, file)), move |s, bench, cx| {
            // A different one may have been marked since.
            let Some(good) = s.beside.good.as_mut().filter(|_| s.beside.mark == mark) else { return };
            (good.bench, good.read_as) = (bench, now);
            s.beside.mark += 1;
            s.show_capture(cx);
        });
        true
    }

    /// Compares what is shown now with the good one, when that is not done or on its way. What was asked before is dropped, with
    /// its answer.
    pub(super) fn ask_beside(&mut self, stay: bool, cx: &mut Context<Self>) {
        if self.renew_good(cx) {
            (self.beside.asked, self.beside.job, self.beside.answer) = (None, None, None);
            return;
        }
        let key = self.beside_key(cx);
        if key == self.beside.asked {
            return;
        }
        (self.beside.asked, self.beside.job, self.beside.answer, self.beside.stay) = (key.clone(), None, None, stay);
        let Some(key) = key else { return };
        let Some(lay) = key.lay.clone() else {
            self.beside.answer = Some(Err("enter a time, such as -1 ms".into()));
            return;
        };
        let Some((good, page, file)) = self.captures.as_ref().and_then(|k| {
            let page = k.bench.clone()?;
            let file = page.rows.get(k.picked?)?.file;
            Some((self.beside.good.clone()?, page, file))
        }) else { return };
        run(self, |s| &mut s.beside.job, "Comparing with the good one", cx, move |signal: &Signal| -> Result<(Key, Out), Why> {
            // The page is held for this copy only: see `Good::bench`.
            let this = one(&page, file);
            drop(page);
            still(&good.path, &good.sha, signal.flag()).map_err(Why::Gone)?;
            calculate(&good.bench, &this, &key.channel, lay, signal.flag()).map_err(Why::Not).map(|out| (key, out))
        }, |s, out, cx| s.take_beside(out, cx));
    }

    fn take_beside(&mut self, out: Result<(Key, Out), Why>, cx: &mut Context<Self>) {
        let now = self.beside_key(cx);
        // A different folder may be open by now, or none. The one that was asked about is compared again when it is back.
        if now.is_none() || now != self.beside.asked {
            self.beside.asked = None;
            return;
        }
        let Some(name) = self.beside.good.as_ref().map(|g| g.name.clone()) else { return };
        self.beside.answer = Some(match out {
            Ok((key, mut out)) => {
                let (x, y) = (Rc::new(std::mem::take(&mut out.x)), Rc::new(std::mem::take(&mut out.y)));
                let under = Curve { name: format!("good: {name} {}", key.channel).into(), unit: scope::unit(&out.unit).map_or("", |u| u.1), ink: c(INKS[7]), x, y, run: 0, dashed: true };
                self.beside.step = out.step;
                Ok(Found { out, under })
            }
            Err(Why::Not(why)) => Err(why),
            Err(Why::Gone(why)) => return self.good_is_gone(&why, cx),
        });
        // The place of a verdict that was clicked stays in sight.
        let go = !self.beside.stay && self.captures.as_ref().is_some_and(|k| k.clicked.is_none());
        self.lay_good(go, cx);
    }

    /// Puts the good curve under the one that is shown, or takes it away when there is no answer for it. With `go`, the chart
    /// goes to the place where the two differ most.
    pub(super) fn lay_good(&mut self, go: bool, cx: &mut Context<Self>) {
        // The good one is a curve in time, and has no place on a spectrum.
        if self.capture_spectrum.is_some() {
            return;
        }
        let Some(chart) = self.captures.as_ref().map(|k| k.chart.clone()) else { return };
        let under = self.found().map(|f| f.under.clone());
        let to = self.found().and_then(|f| Some((f.out.most.filter(|_| go)?, f.out.around)));
        chart.update(cx, |h, cx| {
            // No other curve of this page is dashed.
            h.curves.retain(|x| !x.dashed);
            if let Some(good) = under {
                // The first is drawn first, and lies under the others.
                h.curves.insert(0, good);
            }
            h.hole = h.curves.iter().all(|x| x.x.len() <= CUT_UP_TO).then_some(longest as fn(f64) -> f64);
            // Where the steps are uneven, as with two sample rates, a long one is no gap, and the slow part would be loose dots.
            h.unbroken = if h.hole.is_some() { h.curves.iter().filter(|x| !gaps::even(&x.x)).map(|x| x.x.clone()).collect() } else { vec![] };
            if let Some((at, around)) = to {
                h.look_at(at, around, cx);
            }
            cx.notify();
        });
        cx.notify();
    }

    /// One of the two buttons: the chart goes to that place, with a cursor on it.
    fn go_beside(&mut self, at: f64, cx: &mut Context<Self>) {
        let Some((around, chart)) = self.found().map(|f| f.out.around).zip(self.captures.as_ref().map(|k| k.chart.clone())) else { return };
        chart.update(cx, |h, cx| h.look_at(at, around, cx));
        cx.notify();
    }

    /// "This one is good", of the capture that is shown. The one before it is forgotten.
    fn mark_good(&mut self, cx: &mut Context<Self>) {
        let Some((folder, page, file)) = self.captures.as_ref().and_then(|k| {
            let page = k.bench.clone()?;
            let file = page.rows.get(k.picked?)?.file;
            Some((k.folder.clone(), page, file))
        }) else { return };
        let f = &page.files[file];
        if let Err(why) = usable(f) {
            return self.say(format!("Not marked as the good one. {}.", why.trim_end_matches('.')), false, cx);
        }
        let (path, sha, units) = (folder.join(&f.name), f.sha256.clone(), read_as(&page));
        let name = folder.file_name().map_or(f.name.clone(), |d| format!("{}/{}", d.to_string_lossy(), f.name));
        let said = name.clone();
        run(self, |s| &mut s.beside.marking, "Marking the good one", cx, move |signal: &Signal| -> Result<Good, String> {
            let bench = Arc::new(one(&page, file));
            drop(page);
            still(&path, &sha, signal.flag())?;
            Ok(Good { path, name, sha, read_as: units, bench })
        }, move |s, out, cx| match out {
            Ok(good) => {
                if s.beside.hand.is_none() {
                    let theme = s.theme.clone();
                    let hand = cx.new(|cx| Input::new("Time, such as -1 ms", theme, cx));
                    cx.subscribe(&hand, |s: &mut Self, _, e, cx| if matches!(e, InputEvent::Changed | InputEvent::Enter { .. }) { s.lay_again(true, cx) }).detach();
                    s.beside.hand = Some(hand);
                }
                // A time that was typed is one between two other captures.
                s.beside.way = s.beside.way.filter(|w| *w != "hand");
                s.beside.good = Some(good);
                s.beside.mark += 1;
                s.show_capture(cx);
            }
            Err(why) => {
                s.say_why(format!("{said} {why}, {NOT_MARKED}"), cx);
                s.look_at_captures(cx);
            }
        });
    }

    /// Back to one curve. The good one is forgotten.
    fn stop_beside(&mut self, cx: &mut Context<Self>) {
        let (mark, hand) = (self.beside.mark, self.beside.hand.take());
        self.beside = State { mark, hand, ..State::default() };
        self.show_capture(cx);
        cx.notify();
    }

    /// Says such a reason. The folder that is open can have been read again for the same change just before: that is still said.
    fn say_why(&mut self, text: String, cx: &mut Context<Self>) {
        let again = self.notice.as_ref().is_some_and(|n| n.0.ends_with(READ_AGAIN));
        self.say(if again { format!("{text} {READ_AGAIN}") } else { text }, false, cx);
    }

    fn good_is_gone(&mut self, why: &str, cx: &mut Context<Self>) {
        let name = self.beside.good.as_ref().map(|g| g.name.clone()).unwrap_or_default();
        // A different one that is being marked right now takes its place, and is not dropped with it.
        let marking = self.beside.marking.take();
        self.stop_beside(cx);
        self.beside.marking = marking;
        self.say_why(format!("{NO_MORE} The good one, {name}, {why}. To go on, open it and press This one is good again."), cx);
    }

    /// Looks at the file of the good one when the window comes back, whichever folder is open. An old curve is never shown as
    /// the file of now.
    pub(crate) fn look_at_good(&mut self, cx: &mut Context<Self>) {
        let Some((path, sha)) = self.beside.good.as_ref().map(|g| (g.path.clone(), g.sha.clone())) else { return };
        let mark = self.beside.mark;
        run(self, |s| &mut s.beside.looking, "Looking at the good one", cx, move |signal| still(&path, &sha, signal.flag()), move |s, out, cx| {
            if let Err(why) = out
                && s.beside.good.is_some()
                && s.beside.mark == mark
            {
                s.good_is_gone(&why, cx);
            }
        });
    }

    /// One of [`WAYS`]. By hand begins with the shift that is there.
    fn lay_by(&mut self, way: &'static str, cx: &mut Context<Self>) {
        let now = self.found().map(|f| typed(f.out.shift, f.out.step));
        if way == "hand"
            && self.beside.way != Some("hand")
            && let Some((i, t)) = self.beside.hand.clone().zip(now)
        {
            i.update(cx, |i, cx| i.set(&t, cx));
        }
        self.beside.way = Some(way);
        self.lay_again(false, cx);
    }

    /// So many samples later, or earlier below zero, by hand.
    fn nudge(&mut self, by: f64, cx: &mut Context<Self>) {
        let Some(i) = self.beside.hand.clone() else { return };
        let (step, Some(was)) = (self.beside.step, against::shift(i.read(cx).text())) else { return };
        i.update(cx, |i, cx| i.set(&typed(was + by * step, step), cx));
        self.lay_again(true, cx);
    }

    /// The same two captures, lined up differently. The old curve is there until the new one comes.
    fn lay_again(&mut self, stay: bool, cx: &mut Context<Self>) {
        self.ask_beside(stay, cx);
        if self.beside.job.is_none() {
            self.lay_good(false, cx);
        }
        cx.notify();
    }

    /// Which one is the good one, its name with at most so many characters. It is called the dashed line only while that line is
    /// there.
    fn good_line(&self, most: usize) -> String {
        let name = shortened(self.beside.good.as_ref().map_or("", |g| g.name.as_str()), most);
        if self.found().is_some() { format!("Dashed line: the good one, {name}") } else { format!("The good one: {name}") }
    }

    /// What the page says of the two. Without a comparison there is the first line only.
    fn beside_says(&self, b: &Bench, row: usize) -> Said {
        let only = |answer: String| Said { answer, ..Said::default() };
        if self.is_good(b, row) {
            return only("This is the good one. Click a different capture to compare it, or open a different folder.".into());
        }
        match &self.beside.answer {
            Some(Ok(f)) => f.out.said.clone(),
            Some(Err(why)) => {
                let channel = &b.rows[row].channel;
                let unknown = |r: &Row| r.unit.is_empty() && r.channel.eq_ignore_ascii_case(channel);
                let help = if b.rows[row].unit.is_empty() {
                    format!(" If you know the unit, write it in the limits, such as {channel} unit V.")
                } else if self.beside.good.as_ref().is_some_and(|g| g.bench.rows.iter().any(unknown)) {
                    format!(" If you know the unit, open the folder of the good one and write it in the limits there, such as {channel} unit V.")
                } else {
                    String::new()
                };
                only(format!("Not compared: {}.{help}", why.trim_end_matches('.')))
            }
            None => Said::default(),
        }
    }

    /// The button in the head of the curve. None on the good one itself.
    pub(super) fn good_button(&self, b: &Bench, row: usize, cx: &Context<Self>) -> Option<Stateful<Div>> {
        (!self.is_good(b, row)).then(|| button(&self.theme, "good-one", "This one is good", None, Kind::Quiet, cx.listener(|s, _, _, cx| s.mark_good(cx))).debug_selector(|| "good-one".into()))
    }

    /// The line-up, the two places and the way out, and under them which one is the good one. Nothing without a good one.
    /// `window` is how wide the window is.
    pub(super) fn beside_bar(&self, b: &Bench, row: usize, window: f32, cx: &Context<Self>) -> Option<Div> {
        let (t, s) = (&self.theme, &self.beside);
        if s.good.is_none() {
            let stop = cx.listener(|s: &mut Self, _: &gpui::ClickEvent, _, cx| {
                s.beside.marking = None;
                cx.notify();
            });
            return s.marking.as_ref().and_then(|j| j.line(t, "voltage", "stop-marking", cx, stop)).map(|l| l.px_4());
        }
        let same = self.is_good(b, row);
        let place = |id: &'static str, words: &'static str, at: Option<f64>| at.map(|at| button(t, id, words, None, Kind::Quiet, cx.listener(move |s, _, _, cx| s.go_beside(at, cx))).debug_selector(move || id.into()));
        let (most, first) = self.found().map_or((None, None), |f| (f.out.most, f.out.first));
        let me = cx.entity().downgrade();
        let ways = choice(t, "beside-way", WAYS, s.way.unwrap_or(WAYS[0].0), move |way, _, cx| _ = me.update(cx, |s, cx| s.lay_by(way, cx)));
        let hand = s.hand.as_ref().filter(|_| s.way == Some("hand")).map(|i| {
            div().flex().flex_none().items_center().gap_1().debug_selector(|| "beside-hand".into())
                .child(div().w(px(130.)).child(quarter_kit::pieces::field(t, i.clone(), "", false)))
                .child(icon_button(t, "beside-earlier", "minus", "Good one earlier by one sample", false, cx.listener(|s, _, _, cx| s.nudge(-1., cx))))
                .child(icon_button(t, "beside-later", "plus", "Good one later by one sample", false, cx.listener(|s, _, _, cx| s.nudge(1., cx))))
        });
        // One line: what is left of the rail, the panel of limits and the button for the details, in characters of the small text.
        // Of a longer name the middle is left out. The whole one comes up under the pointer, also when the line is cut at its end.
        let room = ((window - 560.) / 7.).max(0.) as usize;
        let (line, whole) = (self.good_line(room.saturating_sub(27).max(15)), self.good_line(usize::MAX));
        let (whole, theme) = (SharedString::from(whole), t.clone());
        let good = div().id("beside-good").debug_selector(|| "beside-good".into()).role(Role::Label).aria_label(whole.clone()).flex_1().min_w_0().truncate().text_size(px(quarter_kit::scale::LABEL)).text_color(c(t.ink_2)).child(line)
            .tooltip(move |_, cx| tip(whole.clone(), &theme, cx));
        let details = self.found().map(|_| quarter_kit::pieces::day_head(t, "beside-details", "Details", s.details, cx.listener(|s, _, _, cx| {
            s.beside.details = !s.beside.details;
            cx.notify();
        })).h(px(24.)).debug_selector(|| "beside-details".into()));
        Some(div().flex().flex_col().flex_none().gap_1().px_4()
            .child(div().flex().flex_none().flex_wrap().items_center().gap_2()
                .when(!same, |d| d.child(ways).children(hand).children(place("beside-most", "Biggest difference", most)).children(place("beside-first", "First difference", first)))
                .child(button(t, "beside-stop", "Stop comparing", None, Kind::Quiet, cx.listener(|s, _, _, cx| s.stop_beside(cx))).debug_selector(|| "beside-stop".into())))
            .child(div().flex().flex_none().items_center().gap_2().h(px(24.)).child(good).children(details)))
    }

    /// The answer in one line, the warnings in a second one, and the details when they are open. All of it is as high as it needs.
    /// It scrolls only where the window is too low for that, and the curve and its numbers have given way before.
    pub(super) fn beside_words(&self, b: &Bench, row: usize, cx: &Context<Self>) -> Option<AnyElement> {
        let (t, s) = (&self.theme, &self.beside);
        s.good.as_ref()?;
        let stop = cx.listener(|s: &mut Self, _: &gpui::ClickEvent, _, cx| {
            // Clicked again, it is compared again.
            (s.beside.job, s.beside.asked) = (None, None);
            s.beside.answer = Some(Err("it was stopped. Click the capture again to compare it".into()));
            s.lay_good(false, cx);
        });
        let busy = s.job.as_ref().and_then(|j| j.line(t, "voltage", "stop-beside", cx, stop));
        let Said { answer, warnings, details } = self.beside_says(b, row);
        let warnings = warnings.join(" ");
        let heard = SharedString::from(format!("{answer} {warnings}").trim_end().to_string());
        let details = Some(details).filter(|d| s.details && !d.is_empty());
        // Never lower than two lines, so that the chart does not jump when the answer comes.
        Some(div().id("beside-words").debug_selector(|| "beside-words".into()).role(Role::Status).aria_label(heard).flex_shrink(1.).min_h(px(40.)).px_4().mb_1().overflow_y_scroll().follows_focus()
            .text_size(px(quarter_kit::scale::LABEL)).text_color(c(t.ink_2))
            .children(busy)
            .child(div().debug_selector(|| "beside-answer".into()).text_color(c(t.ink)).child(answer))
            .when(!warnings.is_empty(), |d| d.child(div().debug_selector(|| "beside-warnings".into()).text_color(c(t.changed_ink)).child(warnings)))
            .children(details.map(|all| div().id("beside-more").debug_selector(|| "beside-more".into()).role(Role::Note).aria_label(SharedString::from(all.join(" "))).children(all.into_iter().map(|l| div().child(l)))))
            .into_any_element())
    }
}

/// In a real window of GPUI's test platform. The captures are made up: a sample every 1 µs, and every expected number is the
/// sum that stands beside it.
#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{TestAppContext, VisualTestContext, size};

    const VOLTS: &str = "Time (s),CH1 (V)";

    /// `n` samples from 0 on. The time of `y` is in µs, and a value that is no number is an empty cell.
    fn capture(heading: &str, n: u32, y: impl Fn(f64) -> f64) -> String {
        (0..n).map(f64::from).fold(format!("{heading}\n"), |all, t| {
            let v = y(t);
            all + &format!("{:.6},{}\n", t * 1e-6, if v.is_finite() { format!("{v:.5}") } else { String::new() })
        })
    }

    /// From 0 to 3.28 V between `at` and 10 µs later.
    fn rail(at: f64) -> impl Fn(f64) -> f64 {
        move |t| 3.28 * ((t - at) / 10.).clamp(0., 1.)
    }

    /// The rail of 1000 µs at 2.78 V from 1800 µs for 10 µs, 0.5 V lower, and at 2.10 V from 2410 µs for 40 µs, 1.18 V lower.
    fn dips(t: f64) -> f64 {
        if (1800. ..1810.).contains(&t) { 2.78 } else if (2410. ..2450.).contains(&t) { 2.1 } else { rail(1000.)(t) }
    }

    /// Two boards. The first has the good capture and the one with the dips, the second one whose rail comes 1 ms later.
    fn boards(tag: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("voltage-ui-beside-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for (file, text) in [("board-01/a-good.csv", capture(VOLTS, 5000, rail(1000.))), ("board-01/b-dips.csv", capture(VOLTS, 5000, dips)), ("board-02/c-late.csv", capture(VOLTS, 6000, rail(2000.)))] {
            let file = root.join(file);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, text).unwrap();
        }
        root
    }

    fn opened<'a>(cx: &'a mut TestAppContext, dir: &Path) -> (Entity<Volt>, &'a mut VisualTestContext) {
        cx.update(|cx| quarter_kit::settings::init("Voltage", &[], cx));
        let (v, cx) = cx.add_window_view(|window, cx| Volt::new(None, window, cx));
        open(&v, cx, dir);
        (v, cx)
    }

    fn open(v: &Entity<Volt>, cx: &mut VisualTestContext, dir: &Path) {
        v.update(cx, |v, cx| v.open_captures(dir, cx));
        cx.run_until_parked();
    }

    /// A real mouse click on the part with this name.
    fn click(cx: &mut VisualTestContext, name: &'static str) {
        let place = cx.debug_bounds(name).unwrap_or_else(|| panic!("{name} is not drawn"));
        cx.simulate_click(place.center(), gpui::Modifiers::none());
        cx.run_until_parked();
    }

    /// The curves of the chart, the lowest first, and whether each is dashed.
    fn curves(v: &Entity<Volt>, cx: &mut VisualTestContext) -> Vec<(String, bool)> {
        v.read_with(cx, |v, cx| v.captures.as_ref().unwrap().chart.read(cx).curves.iter().map(|c| (c.name.to_string(), c.dashed)).collect())
    }

    /// The cursors of the chart, and the part of the axis in sight.
    fn sight(v: &Entity<Volt>, cx: &mut VisualTestContext) -> (Vec<f64>, (f64, f64)) {
        v.read_with(cx, |v, cx| {
            let chart = v.captures.as_ref().unwrap().chart.read(cx);
            (chart.cursors.clone(), chart.range())
        })
    }

    /// What the page says over the chart, in its parts.
    fn said(v: &Entity<Volt>, cx: &mut VisualTestContext) -> Said {
        v.read_with(cx, |v, _| {
            let k = v.captures.as_ref().unwrap();
            v.beside_says(k.bench.as_ref().unwrap(), k.picked.unwrap())
        })
    }

    /// All of it in one text: the answer, the warnings and the details.
    fn says(v: &Entity<Volt>, cx: &mut VisualTestContext) -> String {
        let s = said(v, cx);
        [vec![s.answer], s.warnings, s.details].concat().join(" ")
    }

    fn notice(v: &Entity<Volt>, cx: &mut VisualTestContext) -> String {
        v.read_with(cx, |v, _| v.notice.clone().unwrap_or_default().0)
    }

    fn one_cursor(cursors: &[f64], at: f64) {
        assert!(cursors.len() == 1 && (cursors[0] - at).abs() < 1e-9, "{cursors:?} is not {at}");
    }

    fn two() -> Vec<(String, bool)> {
        vec![("good: board-01/a-good.csv CH1".into(), true), ("b-dips.csv CH1".into(), false)]
    }

    /// What a person does: "This one is good", a click on the other one, the two buttons, a different folder, and back to one
    /// curve. All with the mouse but the opening of the folders.
    #[gpui::test]
    fn the_good_one_lies_under_every_capture_that_is_clicked(cx: &mut TestAppContext) {
        let root = boards("click");
        let (v, cx) = opened(cx, &root.join("board-01"));
        assert_eq!(curves(&v, cx), [("a-good.csv CH1".to_string(), false)]);
        click(cx, "good-one");
        assert_eq!(curves(&v, cx).len(), 1, "it is not compared with itself");
        assert!(says(&v, cx).starts_with("This is the good one."), "{}", says(&v, cx));
        assert!(cx.debug_bounds("good-one").is_none(), "it is marked already");
        click(cx, "row 1");
        assert_eq!(curves(&v, cx), two());
        // 3.28 - 2.10 = 1.18 V from 2410 µs on. Two sample intervals are 2 µs, and 200 times that is in sight: 400 µs.
        let (cursors, (a, z)) = sight(&v, cx);
        one_cursor(&cursors, 2410e-6);
        assert!(a < 2410e-6 && z > 2410e-6 && (z - a - 400e-6).abs() < 1e-9, "{a} to {z}");
        let said = says(&v, cx);
        assert!(said.starts_with("Differs most at 2.41 ms: 2.10 V here, 3.28 V on the good one, 1.18 V apart.") && said.contains("Within 2.00 µs of that moment, the good one is at 3.28 V or more.") && said.contains("the good one was not moved"), "{said}");
        // 3.28 - 2.78 = 0.5 V, and earlier.
        click(cx, "beside-first");
        one_cursor(&sight(&v, cx).0, 1800e-6);
        click(cx, "beside-most");
        one_cursor(&sight(&v, cx).0, 2410e-6);
        // The rail of the second board rises at 2000 µs, and the good one is moved from 1000 µs to there. Nothing is left over.
        open(&v, cx, &root.join("board-02"));
        assert_eq!(curves(&v, cx), [("good: board-01/a-good.csv CH1".to_string(), true), ("c-late.csv CH1".to_string(), false)]);
        let said = says(&v, cx);
        assert!(said.starts_with("No difference over") && said.contains("moved 1.00 ms later"), "{said}");
        assert!(sight(&v, cx).0.is_empty() && cx.debug_bounds("beside-most").is_none(), "there is no place to go to");
        // The good one begins at 0 + 1 ms on the time of this one, and this one has its own time.
        let x = v.read_with(cx, |v, cx| v.captures.as_ref().unwrap().chart.read(cx).curves.iter().map(|c| c.x[0]).collect::<Vec<_>>());
        assert!((x[0] - 1e-3).abs() < 1e-9 && x[1] == 0., "{x:?}");
        click(cx, "beside-stop");
        assert_eq!(curves(&v, cx), [("c-late.csv CH1".to_string(), false)]);
        assert!(cx.debug_bounds("beside-words").is_none());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The good one is in a folder that is not open. Its file is written again, and then taken away. Driven: the window's own
    /// `look_at_good`, which runs when the window comes to the front.
    #[gpui::test]
    fn a_good_one_that_changed_on_disk_stops_the_comparison(cx: &mut TestAppContext) {
        let root = boards("changed");
        let good = root.join("board-01/a-good.csv");
        let (v, cx) = opened(cx, &root.join("board-01"));
        click(cx, "good-one");
        open(&v, cx, &root.join("board-02"));
        v.update(cx, |v, cx| v.look_at_good(cx));
        cx.run_until_parked();
        assert_eq!(curves(&v, cx).len(), 2, "it is still the same file");
        std::fs::write(&good, capture(VOLTS, 5000, rail(1200.))).unwrap();
        v.update(cx, |v, cx| v.look_at_good(cx));
        cx.run_until_parked();
        assert_eq!(curves(&v, cx), [("c-late.csv CH1".to_string(), false)]);
        assert!(notice(&v, cx).contains("board-01/a-good.csv, changed on disk"), "{}", notice(&v, cx));
        // Marked again, and gone before the next click: the comparison itself finds it.
        open(&v, cx, &root.join("board-01"));
        click(cx, "good-one");
        std::fs::remove_file(&good).unwrap();
        click(cx, "row 1");
        assert_eq!(curves(&v, cx), [("b-dips.csv CH1".to_string(), false)]);
        assert!(notice(&v, cx).contains("can no longer be read"), "{}", notice(&v, cx));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The capture with the dips is asked for, and a different folder is opened before the answer comes.
    #[gpui::test]
    fn an_answer_for_a_different_capture_is_thrown_away(cx: &mut TestAppContext) {
        let root = boards("late-answer");
        let (v, cx) = opened(cx, &root.join("board-01"));
        click(cx, "good-one");
        let next = root.join("board-02");
        v.update(cx, |v, cx| {
            v.captures.as_mut().unwrap().picked = Some(1);
            v.show_capture(cx);
            assert!(v.beside.job.is_some());
            v.open_captures(&next, cx);
        });
        cx.run_until_parked();
        assert!(says(&v, cx).contains("moved 1.00 ms later"), "{}", says(&v, cx));
        assert_eq!(curves(&v, cx)[1].0, "c-late.csv CH1");
        // Asked twice before an answer: the later one counts.
        open(&v, cx, &root.join("board-01"));
        v.update(cx, |v, cx| {
            for way in ["times", "edge", "times"] {
                v.lay_by(way, cx);
            }
            v.captures.as_mut().unwrap().picked = Some(1);
            v.show_capture(cx);
        });
        cx.run_until_parked();
        assert!(says(&v, cx).contains("By the times in the files"), "{}", says(&v, cx));
        // No work of this page holds its captures any more, or a key in the limits would copy all of them.
        assert_eq!(v.read_with(cx, |v, _| Arc::strong_count(v.captures.as_ref().unwrap().bench.as_ref().unwrap())), 1);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A click on a verdict shows the place that decided it, with the good curve there too. The highest value of the capture
    /// with the dips is its 3.28 V, there first at 1010 µs.
    #[gpui::test]
    fn a_verdict_keeps_its_place_and_the_difference_is_one_press_away(cx: &mut TestAppContext) {
        let root = boards("verdict");
        std::fs::write(root.join("board-01/limits.txt"), "CH1 max <= 3.6 V\n").unwrap();
        let (v, cx) = opened(cx, &root.join("board-01"));
        click(cx, "good-one");
        click(cx, "verdict 1");
        assert_eq!(curves(&v, cx), two());
        one_cursor(&sight(&v, cx).0, 1010e-6);
        assert!(cx.debug_bounds("place").is_some(), "the sentence of the verdict stays");
        click(cx, "beside-most");
        one_cursor(&sight(&v, cx).0, 2410e-6);
        // A key in the limits changes no curve: the same answer, without new work.
        v.update(cx, |v, cx| {
            v.judge(cx);
            assert!(v.beside.job.is_none());
        });
        assert_eq!(curves(&v, cx), two());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// All of the page at once in the smallest window: a result that was clicked, the good curve under its own, and the box of the
    /// limits. A half written line lets go of the click. The comparison and the six lines of the box stay.
    #[gpui::test]
    fn a_half_written_limit_leaves_the_comparison_and_the_box_of_the_limits(cx: &mut TestAppContext) {
        let root = boards("together");
        std::fs::write(root.join("board-01/limits.txt"), "CH1 max <= 3.6 V\n").unwrap();
        let (v, cx) = opened(cx, &root.join("board-01"));
        click(cx, "good-one");
        click(cx, "verdict 1");
        cx.simulate_resize(size(px(960.), px(600.)));
        cx.run_until_parked();
        let state = |v: &Entity<Volt>, cx: &mut VisualTestContext| v.read_with(cx, |v, _| {
            let k = v.captures.as_ref().unwrap();
            (k.clicked, k.message())
        });
        assert_eq!(state(&v, cx), (Some(1), None));
        one_cursor(&sight(&v, cx).0, 1010e-6);
        assert!(cx.debug_bounds("place").is_some() && cx.debug_bounds("beside-stop").is_some());
        let limits = v.read_with(cx, |v, _| v.captures.as_ref().unwrap().limits.clone());
        limits.update(cx, |a, cx| a.set_by_automation("CH1 max <= 3.6 V\nCH1 mea", cx));
        cx.run_until_parked();
        let (clicked, message) = state(&v, cx);
        assert_eq!(clicked, None);
        assert!(message.as_ref().is_some_and(|m| m.starts_with("Line 2 was not read. The other lines are checked.")), "{message:?}");
        assert_eq!(curves(&v, cx), two());
        assert!(cx.debug_bounds("place").is_none(), "the sentence of the result goes with the click");
        assert!(cx.debug_bounds("limits-box").unwrap().size.height >= px(crate::captures::BOX - 1.));
        inside(cx, "beside-words", "curve-panel");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A result is clicked, and its file changes on disk. Then the page is read again and says so, and the reason why the capture was
    /// not marked, or why comparing stopped, is still there. The next click takes both away. Driven: the two looks that the window
    /// makes when it comes to the front. Either of them can be done first.
    #[gpui::test]
    fn the_reason_stays_when_the_folder_is_read_again(cx: &mut TestAppContext) {
        let root = boards("reason");
        let dir = root.join("board-01");
        std::fs::write(dir.join("limits.txt"), "CH1 max <= 3.6 V\n").unwrap();
        let (v, cx) = opened(cx, &dir);
        click(cx, "verdict 0");
        std::fs::write(dir.join("a-good.csv"), capture(VOLTS, 5000, rail(1200.))).unwrap();
        click(cx, "good-one");
        assert_eq!(notice(&v, cx), format!("board-01/a-good.csv changed on disk, so it was not marked as the good one. {READ_AGAIN}"));
        click(cx, "verdict 0");
        assert_eq!(notice(&v, cx), "");
        click(cx, "good-one");
        click(cx, "verdict 1");
        assert_eq!(curves(&v, cx), two());
        std::fs::write(dir.join("a-good.csv"), capture(VOLTS, 5000, rail(1400.))).unwrap();
        v.update(cx, |v, cx| {
            v.look_at_captures(cx);
            v.look_at_good(cx);
        });
        cx.run_until_parked();
        let said = notice(&v, cx);
        assert!(said.starts_with("Comparing stopped. The good one, board-01/a-good.csv, changed on disk.") && said.ends_with(READ_AGAIN), "{said}");
        assert_eq!(said.matches(READ_AGAIN).count(), 1, "{said}");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The time by hand, typed and with the two buttons. Driven: the window's own `lay_by` for the choice.
    #[gpui::test]
    fn the_good_one_is_moved_by_hand(cx: &mut TestAppContext) {
        let root = boards("hand");
        let (v, cx) = opened(cx, &root.join("board-01"));
        click(cx, "good-one");
        click(cx, "row 1");
        v.update(cx, |v, cx| v.lay_by("hand", cx));
        cx.run_until_parked();
        let hand = v.read_with(cx, |v, _| v.beside.hand.clone().unwrap());
        assert_eq!(hand.read_with(cx, |i, _| i.text().to_string()), "0 s", "it begins with the shift that was there");
        let before = sight(&v, cx).1;
        let shift = |v: &Entity<Volt>, cx: &mut VisualTestContext| v.read_with(cx, |v, _| v.found().map(|f| f.out.shift));
        hand.update(cx, |i, cx| i.set_by_automation("1 ms", cx));
        cx.run_until_parked();
        assert!((shift(&v, cx).unwrap() - 1e-3).abs() < 1e-12);
        assert!(says(&v, cx).contains("The good one was moved 1.00 ms later, as typed."), "{}", says(&v, cx));
        assert_eq!(sight(&v, cx).1, before, "the view stays where the person looks");
        // 1 ms and one sample of 1 µs.
        v.update(cx, |v, cx| v.nudge(1., cx));
        cx.run_until_parked();
        assert_eq!(hand.read_with(cx, |i, _| i.text().to_string()), "1.001 ms");
        assert!((shift(&v, cx).unwrap() - 1.001e-3).abs() < 1e-12);
        hand.update(cx, |i, cx| i.set_by_automation("soon", cx));
        cx.run_until_parked();
        assert_eq!(curves(&v, cx).len(), 1, "no curve for a time that cannot be read");
        assert!(says(&v, cx).starts_with("Not compared: enter a time"), "{}", says(&v, cx));
        v.update(cx, |v, cx| v.lay_by("edge", cx));
        cx.run_until_parked();
        assert_eq!((curves(&v, cx), shift(&v, cx)), (two(), Some(0.)));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// What does not go together is said, and no curve is drawn for it. A unit that the limits give counts, as on the page.
    #[gpui::test]
    fn what_cannot_be_compared_says_why(cx: &mut TestAppContext) {
        let root = boards("not");
        let dir = root.join("board-01");
        std::fs::write(dir.join("b-dips.csv"), capture("Time (s),CH1 (A)", 5000, dips)).unwrap();
        std::fs::write(dir.join("c-none.csv"), capture("Time (s),CH1", 5000, dips)).unwrap();
        std::fs::write(dir.join("d-untimed.csv"), capture("Time,CH1 (V)", 5000, dips)).unwrap();
        let (v, cx) = opened(cx, &dir);
        click(cx, "row 3");
        click(cx, "good-one");
        assert!(notice(&v, cx).starts_with("Not marked as the good one.") && notice(&v, cx).contains("no unit for its time"), "{}", notice(&v, cx));
        click(cx, "row 0");
        click(cx, "good-one");
        for (row, why) in [("row 1", "Not compared: CH1 is in V on the good one and in A here."), ("row 2", "Not compared: the unit of CH1 is not known in this capture"), ("row 3", "gives no unit for its time")] {
            click(cx, row);
            assert_eq!(curves(&v, cx).len(), 1, "{row}");
            assert_eq!(v.read_with(cx, |v, _| v.good_line(usize::MAX)), "The good one: board-01/a-good.csv", "no dashed line is drawn");
            assert!(says(&v, cx).contains(why), "{}", says(&v, cx));
        }
        std::fs::write(dir.join("limits.txt"), "c-none.csv: CH1 unit V\nCH1 max <= 3.6 V\n").unwrap();
        open(&v, cx, &dir);
        v.update(cx, |v, cx| {
            v.captures.as_mut().unwrap().picked = Some(2);
            v.show_capture(cx);
        });
        cx.run_until_parked();
        assert!(says(&v, cx).starts_with("Differs most at 2.41 ms"), "{}", says(&v, cx));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Everything of the bar is inside the window, also at the width of a small one, with the longest row of buttons.
    #[gpui::test]
    fn every_button_of_the_comparison_is_seen_in_a_narrow_window(cx: &mut TestAppContext) {
        let root = boards("narrow");
        let (v, cx) = opened(cx, &root.join("board-01"));
        click(cx, "good-one");
        click(cx, "row 1");
        v.update(cx, |v, cx| v.lay_by("hand", cx));
        for (wide, high) in [(960., 600.), (1360., 860.)] {
            cx.simulate_resize(size(px(wide), px(high)));
            cx.run_until_parked();
            for name in ["good-one", "beside-hand", "beside-most", "beside-first", "beside-stop", "beside-good", "beside-details", "beside-words"] {
                let b = cx.debug_bounds(name).unwrap_or_else(|| panic!("{name} is not drawn at {wide}"));
                assert!(b.left() >= px(400.) && b.right() <= px(wide) && b.bottom() <= px(high), "{name} at {wide} by {high}: {b:?}");
            }
            // The curve is not squeezed flat, and both rows can be clicked: they end over the panel of the curve.
            let (curve, panel) = (cx.debug_bounds("curve").unwrap(), cx.debug_bounds("curve-panel").unwrap());
            assert!(curve.size.height >= px(95.) && curve.bottom() <= panel.bottom() && panel.bottom() <= px(high), "the curve at {wide} by {high}: {curve:?} in {panel:?}");
            for row in ["row 0", "row 1"] {
                let b = cx.debug_bounds(row).unwrap();
                assert!(b.bottom() <= panel.top(), "{row} at {wide} by {high}: {b:?} over {panel:?}");
            }
            inside(cx, "beside-answer", "beside-words");
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A part of the window is all in a different one, to half a pixel.
    fn inside(cx: &mut VisualTestContext, part: &'static str, whole: &'static str) {
        let (a, b) = (cx.debug_bounds(part).unwrap_or_else(|| panic!("{part} is not drawn")), cx.debug_bounds(whole).unwrap());
        assert!(a.size.height > px(0.) && a.top() >= b.top() - px(0.5) && a.bottom() <= b.bottom() + px(0.5) && a.left() >= b.left() - px(0.5) && a.right() <= b.right() + px(0.5), "{part} {a:?} in {whole} {b:?}");
    }

    /// The late rail has a warning of two sentences. The answer and the warnings are never cut, in both sizes of the window, and
    /// the details open and close with a click. In the large window all of them are seen at once. In the small one they scroll,
    /// and the answer, the button and the curve stay in the panel.
    #[gpui::test]
    fn the_answer_is_whole_and_the_details_open_and_close(cx: &mut TestAppContext) {
        let root = boards("details");
        let (v, cx) = opened(cx, &root.join("board-01"));
        click(cx, "good-one");
        assert!(cx.debug_bounds("beside-details").is_none(), "the good one itself has none");
        open(&v, cx, &root.join("board-02"));
        for (wide, high) in [(960., 600.), (1360., 860.)] {
            cx.simulate_resize(size(px(wide), px(high)));
            cx.run_until_parked();
            for name in ["beside-answer", "beside-warnings"] {
                inside(cx, name, "beside-words");
            }
            inside(cx, "beside-words", "curve-panel");
            assert!(cx.debug_bounds("beside-words").unwrap().bottom() <= cx.debug_bounds("curve").unwrap().top(), "over the curve at {wide}");
            // One line of the name of the good one, whatever the width: the row is as high as the button beside it.
            assert!(cx.debug_bounds("beside-good").unwrap().size.height <= px(24.));
            assert!(cx.debug_bounds("beside-more").is_none(), "closed at first");
            click(cx, "beside-details");
            for name in ["beside-details", "beside-answer", "beside-words", "curve"] {
                inside(cx, name, "curve-panel");
            }
            assert!(cx.debug_bounds("beside-more").is_some());
            if wide > 1000. {
                inside(cx, "beside-more", "beside-words");
            }
            click(cx, "beside-details");
            assert!(cx.debug_bounds("beside-more").is_none(), "closed again at {wide}");
        }
        // The good one itself has no details and no button that would close them: the panel does not stay as high as for them.
        click(cx, "beside-details");
        let high = |cx: &mut VisualTestContext| cx.debug_bounds("curve-panel").unwrap().size.height;
        assert!(high(cx) > px(500.), "{:?}", high(cx));
        open(&v, cx, &root.join("board-01"));
        assert!(cx.debug_bounds("beside-details").is_none() && high(cx) <= px(420.), "{:?}", high(cx));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The good one is moved 1 ms later and has 5000 samples: it covers 1 to 5.999 ms of this one, which goes from 0 to 5.999 ms.
    /// That is 4.999 / 5.999 = 83.3 %. The answer says it, and so does the second line. The details have where that is, how the two
    /// were lined up, and what was measured of each.
    #[gpui::test]
    fn a_part_that_was_not_compared_is_in_the_answer(cx: &mut TestAppContext) {
        let root = boards("part");
        let (v, cx) = opened(cx, &root.join("board-01"));
        click(cx, "good-one");
        open(&v, cx, &root.join("board-02"));
        let s = said(&v, cx);
        assert_eq!(s.answer, "No difference over 3.28 mV in the 83.3 % that was compared.");
        assert_eq!(s.warnings, ["The good one was moved 1.00 ms later.", "Only 83.3 % of this capture was compared."]);
        let details = s.details.join("\n");
        for part in ["Lined up on the first rising edge of CH1 at 1.64 V: the good one was moved 1.00 ms later.", "Not all was compared: the good one covers this capture from 1.00 ms to 5.999 ms only, 83.3 % of it.", "Here: ", "On the good one: "] {
            assert!(details.contains(part), "{part} is not in {details}");
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The name of the good one keeps its begin and its end: with 30 characters at most, 14 of each and the sign for the rest.
    #[test]
    fn a_long_name_is_cut_in_the_middle() {
        assert_eq!(shortened("boards/board-01-good.csv", 30), "boards/board-01-good.csv");
        assert_eq!(shortened("board-07-revision-b/scope-2026-12-24-11-32.csv", 30), "board-07-revis…2-24-11-32.csv");
    }

    /// 99 cells without a number, from 3001 to 3099 µs: the chart drew a straight line there, and the cursor read a value on it.
    #[gpui::test]
    fn a_stretch_without_numbers_is_a_gap_in_the_chart(cx: &mut TestAppContext) {
        let root = boards("gap");
        let dir = root.join("board-02");
        std::fs::write(dir.join("c-late.csv"), capture(VOLTS, 5000, |t| if t > 3000. && t < 3100. { f64::NAN } else { rail(2000.)(t) })).unwrap();
        let (v, cx) = opened(cx, &dir);
        let read = |v: &Entity<Volt>, cx: &mut VisualTestContext, t: f64| v.read_with(cx, |v, cx| {
            let chart = v.captures.as_ref().unwrap().chart.read(cx);
            chart.value(&chart.curves[0], t)
        });
        assert_eq!((read(&v, cx, 3050e-6), read(&v, cx, 2500e-6)), (None, Some(3.28)));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Five samples from 0 to 4 s, 2 s later: 2 to 6 s. From 4.5 to 5.5 s there is the one at 5 s with 30. The one at 4 s has no
    /// number, so nothing is known at 4.5 s. At 5.5 s the line from 30 to 40 is at 35.
    #[test]
    fn the_good_curve_is_cut_to_the_time_that_is_shown() {
        let (x, y) = ([0., 1., 2., 3., 4.], [0., 10., f64::NAN, 30., 40.]);
        assert_eq!(moved(&x, &y, 2., (4.5, 5.5)), (vec![5., 5.5], vec![30., 35.]));
        assert_eq!(moved(&x, &y, 0., (-9., 9.)), (vec![0., 1., 3., 4.], vec![0., 10., 30., 40.]));
        // Both ends between two samples, and no sample inside: 0.25 and 0.75 of the way from 0 to 10.
        assert_eq!(moved(&x, &y, 0., (0.25, 0.75)), (vec![0.25, 0.75], vec![2.5, 7.5]));
        // The ends are samples themselves, and are there once.
        assert_eq!(moved(&x, &y, 0., (3., 4.)), (vec![3., 4.], vec![30., 40.]));
        assert_eq!(moved(&x, &y, 0., (20., 30.)), (vec![], vec![]), "no time in common");
        // Steps of 1 s, then nothing from 3 to 13 s: no line is drawn over a gap.
        assert_eq!(moved(&[0., 1., 2., 3., 13.], &[0., 0., 0., 0., 9.], 0., (0., 8.)), (vec![0., 1., 2., 3.], vec![0.; 4]));
    }

    /// The good one has a sample every 1 ms from -5 to 10 ms, this one every 1 µs from 0 to 4.999 ms. By the times in the files,
    /// the good curve goes from 0 to 4.999 ms. With one sample more on each side the axis went from -1 to 5 ms.
    #[gpui::test]
    fn a_good_one_with_few_samples_does_not_move_the_axis(cx: &mut TestAppContext) {
        let root = boards("coarse");
        let coarse = (-5..=10).map(f64::from).fold(format!("{VOLTS}\n"), |all, ms| all + &format!("{:.3},{:.2}\n", ms * 1e-3, if ms > 0.5 { 3.28 } else { 0. }));
        std::fs::write(root.join("board-01/a-good.csv"), coarse).unwrap();
        let (v, cx) = opened(cx, &root.join("board-01"));
        click(cx, "good-one");
        click(cx, "row 1");
        v.update(cx, |v, cx| v.lay_by("times", cx));
        cx.run_until_parked();
        assert_eq!(curves(&v, cx), two());
        let ends = v.read_with(cx, |v, cx| {
            let x = &v.captures.as_ref().unwrap().chart.read(cx).curves[0].x;
            (x[0], x[x.len() - 1])
        });
        assert!(ends.0.abs() < 1e-12 && (ends.1 - 4.999e-3).abs() < 1e-12, "{ends:?}");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Two sample rates: 2600 samples 1 µs apart, up to 2599 µs, then 2400 samples 10 µs apart from 2600 µs on. The slow part is
    /// no row of gaps: at 2605 µs, between two of its samples, the line has their 3.28 V.
    #[gpui::test]
    fn a_slow_part_of_a_capture_is_still_a_line(cx: &mut TestAppContext) {
        let root = boards("rates");
        let dir = root.join("board-02");
        let text = (0..5000).map(f64::from).map(|k| if k < 2600. { k } else { 2600. + 10. * (k - 2600.) }).fold(format!("{VOLTS}\n"), |all, us| all + &format!("{:.6},3.28\n", us * 1e-6));
        std::fs::write(dir.join("c-late.csv"), text).unwrap();
        let (v, cx) = opened(cx, &dir);
        let at = v.read_with(cx, |v, cx| {
            let chart = v.captures.as_ref().unwrap().chart.read(cx);
            chart.value(&chart.curves[0], 2605e-6)
        });
        assert_eq!(at, Some(3.28));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Neither file of the first board names a unit. The good one is marked first and the unit is typed in the limits after that:
    /// it counts for both, and the good one keeps it when a different folder is opened. 2.41 ms and 1 ms are as in the first test.
    #[gpui::test]
    fn a_unit_that_is_typed_later_counts_for_the_good_one_too(cx: &mut TestAppContext) {
        let root = boards("unit");
        let dir = root.join("board-01");
        std::fs::write(dir.join("a-good.csv"), capture("Time (s),CH1", 5000, rail(1000.))).unwrap();
        std::fs::write(dir.join("b-dips.csv"), capture("Time (s),CH1", 5000, dips)).unwrap();
        let (v, cx) = opened(cx, &dir);
        click(cx, "good-one");
        open(&v, cx, &root.join("board-02"));
        assert!(says(&v, cx).contains("not known in the good one") && says(&v, cx).contains("open the folder of the good one"), "{}", says(&v, cx));
        open(&v, cx, &dir);
        click(cx, "row 1");
        assert!(says(&v, cx).contains("write it in the limits, such as CH1 unit V"), "{}", says(&v, cx));
        let limits = v.read_with(cx, |v, _| v.captures.as_ref().unwrap().limits.clone());
        limits.update(cx, |a, cx| a.set_by_automation("CH1 unit V\nCH1 max <= 3.6 V\n", cx));
        cx.run_until_parked();
        assert_eq!(curves(&v, cx), two());
        assert!(says(&v, cx).starts_with("Differs most at 2.41 ms"), "{}", says(&v, cx));
        assert_eq!(v.read_with(cx, |v, _| Arc::strong_count(v.captures.as_ref().unwrap().bench.as_ref().unwrap())), 1, "no work holds the page");
        open(&v, cx, &root.join("board-02"));
        assert!(says(&v, cx).contains("moved 1.00 ms later"), "{}", says(&v, cx));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The old good one is found to be gone while a different one is being marked: the new one stays. Driven: the window's own
    /// functions, since both have to come before the first answer.
    #[gpui::test]
    fn a_new_good_one_is_not_dropped_with_the_old_one(cx: &mut TestAppContext) {
        let root = boards("both");
        let (v, cx) = opened(cx, &root.join("board-01"));
        click(cx, "good-one");
        click(cx, "row 1");
        v.update(cx, |v, cx| {
            v.mark_good(cx);
            v.good_is_gone("changed on disk", cx);
        });
        cx.run_until_parked();
        assert_eq!(v.read_with(cx, |v, _| v.beside.good.as_ref().map(|g| g.name.clone())), Some("board-01/b-dips.csv".to_string()));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The box gives back the time that it was given, also one of 1.7e9 s with thousandths, which has more than nine digits.
    #[test]
    fn a_time_in_the_box_reads_back_as_itself() {
        for (t, step, text) in [(1.234e-3, 1e-6, "1.234 ms"), (-1e-3, 1e-6, "-1.00 ms"), (0., 1e-6, "0 s"), (1_700_000_000.001, 1e-3, "1700000000.001 s")] {
            assert_eq!(typed(t, step), text);
            assert!(against::shift(text).is_some_and(|v| (v - t).abs() <= 0.01 * step), "{text}");
        }
    }
}
