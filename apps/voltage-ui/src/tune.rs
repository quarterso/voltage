//! Tuning over the curves: a curve that a person adds, such as `V(in,out)*I(R1)`, and the run that is kept to see what a change
//! does. The kept run is for the eye only: no limit, rating or report is ever held against it. And the arrow keys, which take the
//! value of a part to the next one of its series.

use std::rc::Rc;
use std::sync::Arc;

use gpui::{Context, Div, Entity, Hsla, KeyDownEvent, Role, SharedString, Window, div, prelude::*, px};
use quarter_kit::chart::Curve;
use quarter_kit::input::{Input, InputEvent};
use quarter_kit::{Kind, button, c, icon};
use quarter_schematic::{Item, Sheet, symbol};
use quarter_shell::theme::Theme;
use quarter_spice::{Plot, Series};
use voltage::measure;
use voltage::tune;
use voltage::work::{Answer, plain_name};

use crate::state::{Below, Trace, Volt, is_trace};

/// The curves of a formula, one for each run of a `.step`, or why there are none.
type Got = Result<Vec<(String, Plot)>, String>;

/// A curve that a person added.
pub struct Added {
    /// The formula, which is also the name of its trace.
    pub text: String,
    /// None while it is worked out, and while the drawing has no answer.
    pub got: Option<Got>,
    /// The same of the run that is kept.
    pub before: Vec<(String, Plot)>,
}

/// Behind the name of a curve of the kept run.
const BEFORE: &str = ", before";

/// Whether a curve of the chart is one of the kept run.
pub fn is_before(curve: &Curve) -> bool {
    curve.name.ends_with(BEFORE)
}

/// The curve of the kept run that goes with one of this run.
pub fn before_of<'a>(all: &'a [Curve], now: &Curve) -> Option<&'a Curve> {
    all.iter().find(|b| b.unit == now.unit && b.name.strip_suffix(BEFORE) == Some(now.name.as_ref()))
}

/// A run that is kept while the circuit is changed.
pub struct Kept {
    answer: Arc<Answer>,
    sheet: Sheet,
    /// The kind of the run, and what is along its axis.
    of: (&'static str, String),
    /// "Before: R1 100. Now: R1 150."
    pub words: String,
}

/// The kind of a run in words.
fn kind(title: &str, axis: &str) -> String {
    match title {
        "Transient" => "over time".into(),
        "AC" => "over frequency".into(),
        "DC sweep" => format!("a sweep of {axis}"),
        _ => format!("\"{title}\""),
    }
}

pub struct Tune {
    /// "Add a curve".
    pub ask: Entity<Input>,
    /// Why what stands in the box is not drawn.
    pub wrong: Option<String>,
    pub added: Vec<Added>,
    pub kept: Option<Kept>,
    /// The arrow steps that Undo can take back, and those that Redo can do again, with the part still picked.
    pub steps: (usize, usize),
    /// The same drawing is opened again, because its file changed: what was added, kept and typed stays.
    pub stays: bool,
    /// Counts what is worked out for the added curves: only the last lands.
    ticket: u64,
    /// Counts the drawings. A formula asked for with Enter lands as long as its drawing is in front, whatever runs meanwhile.
    drawing: u64,
}

impl Tune {
    pub fn new(theme: &Theme, window: &Window, cx: &mut Context<Volt>) -> Tune {
        let ask = cx.new(|cx| Input::new("Add a curve, such as V(a,b)", theme.clone(), cx));
        cx.subscribe_in(&ask, window, |s: &mut Volt, _, e, w, cx| match e {
            InputEvent::Changed => {
                s.tune.wrong = None;
                cx.notify();
            }
            InputEvent::Enter { .. } => s.add_curve(w, cx),
            InputEvent::Escape => {
                s.tune.wrong = None;
                w.focus(&s.focus, cx);
                cx.notify();
            }
            _ => {}
        })
        .detach();
        Tune { ask, wrong: None, added: vec![], kept: None, steps: (0, 0), stays: false, ticket: 0, drawing: 0 }
    }

    /// Whether a trace is one that a person added.
    pub fn has(&self, name: &str) -> bool {
        self.added.iter().any(|a| a.text == name)
    }

    pub fn texts(&self) -> Vec<String> {
        self.added.iter().map(|a| a.text.clone()).collect()
    }

    /// What was worked out goes with the answer it was worked out from.
    pub fn no_answer(&mut self) {
        self.ticket += 1;
        self.added.iter_mut().for_each(|a| a.got = None);
    }
}

impl Volt {
    /// Of another drawing: nothing that was added or kept stays.
    pub fn drop_tune(&mut self, cx: &mut Context<Self>) {
        if self.tune.stays {
            return self.tune.no_answer();
        }
        self.tune.ticket += 1;
        self.tune.drawing += 1;
        if self.tune.kept.take().is_some() {
            self.say("The run that you kept was of the drawing before, and is gone.", true, cx);
        }
        self.tune.added.clear();
        self.tune.wrong = None;
        self.tune.ask.update(cx, |i, cx| i.set("", cx));
    }

    /// Goes to the box, or says why there is nothing to add a curve to.
    pub fn ask_curve(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.below = Below::Curves;
        if self.plot().is_none() {
            return self.say(self.no_curves(), false, cx);
        }
        let to = self.tune.ask.read(cx).focus.clone();
        window.focus(&to, cx);
        cx.notify();
    }

    fn no_curves(&self) -> &'static str {
        if self.rest().is_some() { "This drawing is worked out at rest and has no curves. Pick Time or Frequency at the right." } else { "There are no curves yet. Press Run (F5)." }
    }

    /// Draws the formula in the box. One that cannot be drawn stays in the box, with the reason beside it.
    fn add_curve(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = tune::formula(self.tune.ask.read(cx).text());
        self.tune.wrong = None;
        if text.is_empty() {
            return cx.notify();
        }
        let Some(p) = self.plot() else {
            self.tune.wrong = Some(self.no_curves().into());
            return cx.notify();
        };
        // A curve that the run has, or one that was added before, is only turned on.
        let there = tune::same_as(p, &text).or_else(|| self.tune.added.iter().find(|a| a.text.eq_ignore_ascii_case(&text)).map(|a| a.text.clone()));
        if let Some(name) = there {
            self.turn_on(name);
            self.curve_added(&text, window, cx);
            return self.draw_curves(cx);
        }
        let (mine, run, answer, kept) = (self.tune.drawing, self.ticket, self.answer.clone(), self.tune.kept.as_ref().map(|k| k.answer.clone()));
        cx.spawn_in(window, async move |this, cx| {
            let (text, got, before) = cx
                .background_spawn(async move {
                    let got = tune::added(&answer, &text);
                    let before = kept.and_then(|k| tune::added(&k, &text).ok()).unwrap_or_default();
                    (text, got, before)
                })
                .await;
            this.update_in(cx, |s, w, cx| {
                // Another drawing is in front, or Enter was pressed twice.
                if s.tune.drawing != mine || s.tune.added.iter().any(|a| a.text.eq_ignore_ascii_case(&text)) {
                    return;
                }
                let fresh = s.ticket == run;
                match got {
                    // The reason stands beside the formula that it is of, and not beside another one that is being typed.
                    Err(why) => {
                        let why = why.trim_end_matches('.').to_string();
                        if s.in_box(&text, cx) { s.tune.wrong = Some(format!("{why}.")) } else { s.say(format!("{text} is not drawn: {why}."), false, cx) }
                    }
                    Ok(got) => {
                        // Of a run before this one it is worked out again.
                        s.tune.added.push(Added { text: text.clone(), got: fresh.then_some(Ok(got)), before });
                        s.turn_on(text.clone());
                        s.curve_added(&text, w, cx);
                        s.draw_curves(cx);
                    }
                }
                if s.tune.added.iter().any(|a| a.got.is_none()) {
                    s.work_added(cx);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn turn_on(&mut self, name: String) {
        match self.traces.iter_mut().find(|t| t.name.eq_ignore_ascii_case(&name)) {
            Some(t) => t.on = true,
            None => self.traces.push(Trace { name, on: true }),
        }
    }

    /// Whether the box still has this formula.
    fn in_box(&self, text: &str, cx: &Context<Self>) -> bool {
        tune::formula(self.tune.ask.read(cx).text()) == text
    }

    /// The box is empty again, and the keyboard is back on the sheet. What was typed since then stays, with the keyboard.
    fn curve_added(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.in_box(text, cx) {
            self.tune.ask.update(cx, |i, cx| i.set("", cx));
            if self.tune.ask.read(cx).focus.is_focused(window) {
                window.focus(&self.focus, cx);
            }
        }
        cx.notify();
    }

    /// Works the added curves out anew from the answer that is there, away from the window. A run under way brings its own.
    pub fn work_added(&mut self, cx: &mut Context<Self>) {
        if self.working || self.tune.added.is_empty() || self.plot().is_none() {
            return;
        }
        self.tune.ticket += 1;
        let (mine, run, answer, texts) = (self.tune.ticket, self.ticket, self.answer.clone(), self.tune.texts());
        cx.spawn(async move |this, cx| {
            let all = cx.background_spawn(async move { all_added(&answer, texts) }).await;
            this.update(cx, |s, cx| {
                if s.tune.ticket == mine && s.ticket == run {
                    s.added_land(all, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// Takes what a run gave for the added curves. One that was added meanwhile is worked out now.
    pub fn added_land(&mut self, all: Vec<(String, Got)>, cx: &mut Context<Self>) {
        for (text, got) in all {
            if let Some(a) = self.tune.added.iter_mut().find(|a| a.text == text) {
                a.got = Some(got);
            }
        }
        self.draw_curves(cx);
        cx.notify();
        if self.tune.added.iter().any(|a| a.got.is_none()) {
            self.work_added(cx);
        }
    }

    /// The added curves of the analysis in front, as the answer has its own.
    pub fn added_curves(&self, p: &Plot) -> Vec<(String, &Plot, &Series)> {
        let mine = self.tune.added.iter().filter_map(|a| a.got.as_ref()?.as_ref().ok()).flatten();
        mine.filter(|(_, own)| own.title == p.title).filter_map(|(name, own)| Some((name.clone(), own, own.series.first()?))).collect()
    }

    /// Keeps the run in front: its curves stay, pale and dashed, while the circuit is changed. A run that was kept before is
    /// replaced.
    pub fn keep_run(&mut self, cx: &mut Context<Self>) {
        self.below = Below::Curves;
        if self.working {
            return self.say("The run is not done yet. Keep it when its curves are here.", false, cx);
        }
        let Some(p) = self.plot() else { return self.say(self.no_curves(), false, cx) };
        let of = (p.title, p.axis.clone());
        let sheet = self.desk.sheet.clone();
        let words = tune::difference(&sheet, &sheet);
        self.tune.kept = Some(Kept { answer: Arc::new(self.answer.clone()), sheet, of, words });
        for a in &mut self.tune.added {
            a.before = a.got.as_ref().and_then(|g| g.as_ref().ok()).cloned().unwrap_or_default();
        }
        self.draw_curves(cx);
        cx.notify();
    }

    pub fn drop_kept(&mut self, cx: &mut Context<Self>) {
        self.tune.kept = None;
        self.tune.added.iter_mut().for_each(|a| a.before.clear());
        self.draw_curves(cx);
        cx.notify();
    }

    /// The drawing is another one now: the line says what is different from the kept run.
    pub fn compare_kept(&mut self) {
        if let Some(k) = &mut self.tune.kept {
            k.words = tune::difference(&k.sheet, &self.desk.sheet);
        }
    }

    /// A run over something else has nothing to lay over the kept one. It goes, and the window says so.
    pub fn check_kept(&mut self, cx: &mut Context<Self>) {
        let Some(k) = &self.tune.kept else { return };
        let now = match self.plot() {
            Some(p) if k.of.0 == p.title && k.of.1.eq_ignore_ascii_case(&p.axis) => return,
            Some(p) => kind(p.title, &p.axis),
            None if self.answer.faults.is_empty() && self.rest().is_some() => "at rest".into(),
            // Nothing was worked out: the kept run waits for the next one.
            None => return,
        };
        let said = format!("The run that you kept is gone: it was {}, and this one is {now}.", kind(k.of.0, &k.of.1));
        self.drop_kept(cx);
        self.say(said, true, cx);
    }

    /// The curves of the kept run for the traces that are shown, pale and dashed. `ink` is the colour of a trace, and None for
    /// the steps of a `.step`, which have a colour each.
    pub fn before_curves(&self, p: &Plot, axes: &[Rc<Vec<f64>>], ink: &dyn Fn(&str) -> Option<Hsla>) -> Vec<Curve> {
        let Some(k) = self.tune.kept.as_ref().filter(|k| k.of.0 == p.title && k.of.1.eq_ignore_ascii_case(&p.axis)) else { return vec![] };
        let Some(own) = tune::front(&k.answer) else { return vec![] };
        let mut all = k.answer.curves_of(own);
        all.extend(self.tune.added.iter().flat_map(|a| &a.before).filter_map(|(name, own)| Some((name.clone(), own, own.series.first()?))));
        // Curves on the same points share them.
        let mut mine: Vec<Rc<Vec<f64>>> = axes.to_vec();
        let mut out = vec![];
        for t in self.traces.iter().filter(|t| t.on) {
            let ink = ink(&t.name).unwrap_or_else(|| c(self.theme.ink_3)).opacity(0.5);
            for (name, own, s) in all.iter().filter(|x| is_trace(&x.0, &t.name)) {
                let x = match mine.iter().find(|x| ***x == own.x) {
                    Some(x) => x.clone(),
                    None => {
                        mine.push(Rc::new(own.x.clone()));
                        mine[mine.len() - 1].clone()
                    }
                };
                let run = if own.curve < own.x.len() { own.curve } else { 0 };
                let one = |name: String, unit: &'static str, y: Vec<f64>| Curve { name: format!("{name}{BEFORE}").into(), unit, ink, x: x.clone(), y: Rc::new(y), run, dashed: true };
                let name = plain_name(name);
                if s.imag.is_empty() {
                    out.push(one(name.into(), s.unit, s.values.clone()));
                } else {
                    let phase: Vec<f64> = s.values.iter().zip(&s.imag).map(|(re, im)| im.atan2(*re).to_degrees()).collect();
                    out.push(one(name.into(), "dB", measure::decibels(&s.values, &s.imag)));
                    out.push(one(format!("{name} phase"), "°", measure::unwrap(&phase)));
                }
            }
        }
        out
    }

    /// Takes the value of the part that is picked to the next one above or below: of E24, or with `fine` of E96. One step to
    /// undo. A value that is no plain number is not changed, and the window says why.
    pub fn step_up(&mut self, up: bool, fine: bool, cx: &mut Context<Self>) {
        let one = if self.desk.picked.len() == 1 { self.desk.picked.first().copied() } else { None };
        let Some((i, p)) = one.and_then(|i| if let Some(Item::Part(p)) = self.desk.sheet.items.get(i) { Some((i, p)) } else { None }) else {
            return self.say("Pick one part first. Its value then goes one step up or down.", false, cx);
        };
        let name = p.name().to_string();
        let new = if symbol(&p.symbol).is_some_and(|s| s.unit.is_empty()) { Err(format!("has a model{}, and no value to step", if p.value().is_empty() { String::new() } else { format!(", {}", p.value()) })) } else { tune::stepped(p.value(), up, if fine { 96 } else { 24 }) };
        let new = match new {
            Ok(v) => v,
            Err(why) => return self.say(format!("{name} {why}."), false, cx),
        };
        self.desk.step();
        if let Some(Item::Part(p)) = self.desk.sheet.items.get_mut(i) {
            p.set("Value", &new);
        }
        // What was wrong with the last press is not wrong with this one.
        self.notice = None;
        let steps = (self.tune.steps.0 + 1, 0);
        self.show_value(i, cx);
        self.tune.steps = steps;
        self.changed(cx);
    }

    /// The boxes at the right say the value that the sheet has. The box keeps the keyboard.
    fn show_value(&mut self, i: usize, cx: &mut Context<Self>) {
        let own = self.boxes.all.iter().find(|b| b.0 == "value").map(|b| b.1.clone()).filter(|_| self.boxes.about == Some(i) && self.boxes.form.is_none());
        let value = if let Some(Item::Part(p)) = self.desk.sheet.items.get(i) { p.value().to_string() } else { String::new() };
        match own {
            Some(b) => b.update(cx, |b, cx| b.set(&value, cx)),
            // A source has a box for each number of its form.
            None => self.picked(cx),
        }
    }

    /// Takes back one arrow step, or does it again, and keeps the part picked, so the arrows go on from there. False when the
    /// last change was no arrow step.
    pub fn undo_step(&mut self, back: bool, cx: &mut Context<Self>) -> bool {
        let (done, undone) = self.tune.steps;
        if (if back { done } else { undone }) == 0 {
            return false;
        }
        let name = |s: &Self, i: usize| if let Some(Item::Part(p)) = s.desk.sheet.items.get(i) { Some(p.name().to_string()) } else { None };
        let one = self.desk.picked.first().copied();
        let was = one.and_then(|i| name(self, i));
        if !(if back { self.desk.undo() } else { self.desk.redo() }) {
            self.tune.steps = (0, 0);
            return false;
        }
        match one.filter(|i| was.is_some() && name(self, *i) == was) {
            Some(i) => {
                self.desk.picked = [i].into();
                self.show_value(i, cx);
                self.tune.steps = if back { (done - 1, undone + 1) } else { (done + 1, undone - 1) };
            }
            None => self.picked(cx),
        }
        self.changed(cx);
        true
    }

    /// The keys that the Value box has more than another box: Up and Down step the value, with Shift in finer steps, and Undo takes
    /// such a step back. All else goes on to the box.
    pub fn value_key(&mut self, e: &KeyDownEvent, cx: &mut Context<Self>) {
        let (k, m) = (e.keystroke.key.as_str(), e.keystroke.modifiers);
        // The menu of the box has the arrows while it is open.
        if self.boxes.all.iter().any(|b| b.0 == "value" && b.1.read(cx).menu_open()) {
            return;
        }
        let held = m.control || m.platform;
        let mine = match k {
            "up" | "down" if !held => {
                self.step_up(k == "up", m.shift, cx);
                true
            }
            "z" if held && !m.alt => self.undo_step(!m.shift, cx),
            "y" if held && !m.alt => self.undo_step(false, cx),
            _ => false,
        };
        if mine {
            cx.stop_propagation();
        }
    }

    /// Between the tabs and the curves: the box, the run that is kept, and what there is to say of both.
    pub fn tune_strip(&self, cx: &Context<Self>) -> Div {
        let t = &self.theme;
        let missing = || self.tune.added.iter().find_map(|a| match &a.got { Some(Err(why)) => Some(format!("{} is not drawn: {}.", a.text, why.trim_end_matches('.'))), _ => None });
        let bad = self.tune.wrong.clone().or_else(missing);
        let ink = if bad.is_some() { t.changed_ink } else { t.ink_2 };
        let said = bad.or_else(|| self.tune.kept.as_ref().map(|k| k.words.clone()));
        let keep = format!("Keep this run   {}", quarter_kit::key_text(&self.key_of("view.keep-run", cx)));
        div().flex().flex_none().w_full().min_w_0().items_center().gap_2().px_3().pt_1()
            .child(div().flex().flex_none().w(px(230.)).font_family(t.font_mono).text_size(px(quarter_kit::scale::LABEL)).child(quarter_kit::pieces::field(t, self.tune.ask.clone(), "", false)))
            .child(button(t, "keep-run", keep, None, Kind::Quiet, cx.listener(|s, _, w, cx| s.command("view.keep-run", w, cx))).debug_selector(|| "keep-run".into()))
            .when(self.tune.kept.is_some(), |d| {
                d.child(quarter_kit::reach(t, div().id("drop-kept")).role(Role::Button).aria_label(SharedString::from("Take the kept run away")).debug_selector(|| "drop-kept".into()).flex().flex_none().items_center().gap_1p5().h(px(22.)).px_2().rounded_full().cursor_pointer().bg(c(t.surface_hover)).text_size(px(quarter_kit::scale::NOTE)).child("before").child(icon("x", 11., c(t.ink_3))).on_click(cx.listener(|s, _, w, cx| {
                    w.focus(&s.focus, cx);
                    s.drop_kept(cx);
                })))
            })
            .children(said.map(|w| div().flex_1().min_w_0().whitespace_normal().line_clamp(2).text_size(px(quarter_kit::scale::NOTE)).text_color(c(ink)).child(w)))
    }
}

/// Every formula with its curves, in the thread of the run.
pub fn all_added(answer: &Answer, texts: Vec<String>) -> Vec<(String, Got)> {
    texts.into_iter().map(|t| { let got = tune::added(answer, &t); (t, got) }).collect()
}

#[cfg(test)]
mod window_tests {
    use std::time::Duration;

    use super::*;

    fn opened<'a>(cx: &'a mut gpui::TestAppContext, id: &str) -> (Entity<Volt>, &'a mut gpui::VisualTestContext) {
        cx.update(|cx| quarter_kit::settings::init("Voltage", &[], cx));
        let (v, cx) = cx.add_window_view(|window, cx| Volt::new(None, window, cx));
        open(&v, cx, id);
        (v, cx)
    }

    fn open(v: &Entity<Volt>, cx: &mut gpui::VisualTestContext, id: &str) {
        let sample = voltage::samples::SAMPLES.iter().find(|s| s.id == id).unwrap();
        v.update(cx, |v, cx| {
            // Nothing asks about work that is not saved.
            v.desk = voltage::desk::Desk::open(v.desk.sheet.clone());
            v.open_sample(sample, cx);
        });
        settle(cx);
    }

    fn settle(cx: &mut gpui::VisualTestContext) {
        cx.executor().advance_clock(Duration::from_secs(5));
        cx.run_until_parked();
    }

    fn press(cx: &mut gpui::VisualTestContext, keys: &str) {
        cx.simulate_keystrokes(keys);
        settle(cx);
    }

    /// T, the formula, Enter.
    fn add(v: &Entity<Volt>, cx: &mut gpui::VisualTestContext, formula: &str) {
        press(cx, "t");
        let ask = v.read_with(cx, |v, _| v.tune.ask.clone());
        ask.update(cx, |b, cx| b.set_by_automation(formula, cx));
        press(cx, "enter");
    }

    fn curve(v: &Entity<Volt>, cx: &mut gpui::VisualTestContext, name: &str) -> Option<quarter_kit::chart::Curve> {
        v.read_with(cx, |v, cx| v.chart.read(cx).curves.iter().find(|c| c.name.as_ref() == name).cloned())
    }

    fn set(v: &Entity<Volt>, cx: &mut gpui::VisualTestContext, name: &str, value: &str) {
        v.update(cx, |v, cx| {
            let i = v.desk.sheet.parts().find(|(_, p)| p.name() == name).unwrap().0;
            if let Item::Part(p) = &mut v.desk.sheet.items[i] {
                p.set("Value", value);
            }
            v.changed(cx);
        });
        settle(cx);
    }

    #[gpui::test]
    fn a_formula_is_a_curve_like_the_others(cx: &mut gpui::TestAppContext) {
        let (v, cx) = opened(cx, "rlc");
        add(&v, cx, "V(in, out)");
        add(&v, cx, "V(in,out)*I(R1)");
        let (d, w) = (curve(&v, cx, "V(in,out)").unwrap(), curve(&v, cx, "V(in,out)*I(R1)").unwrap());
        assert_eq!((d.unit, w.unit, d.dashed), ("V", "W", false));
        let (i, o) = (curve(&v, cx, "V(in)").unwrap(), curve(&v, cx, "V(out)").unwrap());
        assert!(d.ink != i.ink && d.ink != o.ink && std::rc::Rc::ptr_eq(&d.x, &i.x));
        assert!(d.y.iter().zip(i.y.iter().zip(o.y.iter())).all(|(d, (i, o))| *d == i - o));
        let back = v.update_in(cx, |v, w, cx| (v.focus.is_focused(w), v.tune.ask.read(cx).text().to_string()));
        assert_eq!(back, (true, String::new()), "the box is empty and the keyboard is on the sheet");
        // It follows the circuit.
        set(&v, cx, "R1", "200");
        assert!(curve(&v, cx, "V(in,out)").is_none(), "no curve of the drawing before the change");
        press(cx, "f5");
        let new = curve(&v, cx, "V(in,out)*I(R1)").unwrap();
        assert!(new.y != w.y);
        // Its chip takes it away for good.
        v.update(cx, |v, cx| v.toggle_trace("V(in,out)", cx));
        assert!(curve(&v, cx, "V(in,out)").is_none());
        assert_eq!(v.read_with(cx, |v, _| v.tune.texts()), ["V(in,out)*I(R1)"]);
        // Another drawing has none of it.
        open(&v, cx, "rectifier");
        assert!(v.read_with(cx, |v, _| v.tune.added.is_empty()) && curve(&v, cx, "V(in,out)*I(R1)").is_none());
    }

    #[gpui::test]
    fn a_name_that_is_not_there_leaves_the_box_open_and_says_so(cx: &mut gpui::TestAppContext) {
        let (v, cx) = opened(cx, "rlc");
        add(&v, cx, "I(R9)*2");
        v.read_with(cx, |v, cx| {
            let why = v.tune.wrong.clone().unwrap();
            assert!(why.starts_with("I(R9) is not in this run. It has ") && why.contains("V(out)"), "{why}");
            assert_eq!(v.tune.ask.read(cx).text(), "I(R9)*2");
            assert!(v.tune.added.is_empty() && v.chart.read(cx).curves.len() == 2);
        });
        // The plain name of a curve only turns that curve on.
        let ask = v.read_with(cx, |v, _| v.tune.ask.clone());
        ask.update(cx, |b, cx| b.set_by_automation("i(r1)", cx));
        press(cx, "enter");
        assert!(curve(&v, cx, "I(R1)").is_some() && v.read_with(cx, |v, _| v.tune.wrong.is_none() && v.tune.added.is_empty()));
    }

    /// Enter, and the next formula at once: the first is drawn, and what is typed since then is not taken away.
    #[gpui::test]
    fn what_is_typed_while_a_curve_is_worked_out_stays(cx: &mut gpui::TestAppContext) {
        let (v, cx) = opened(cx, "rlc");
        press(cx, "t");
        let ask = v.read_with(cx, |v, _| v.tune.ask.clone());
        v.update_in(cx, |v, w, cx| {
            v.tune.ask.update(cx, |b, cx| b.set("V(in,out)", cx));
            v.add_curve(w, cx);
            // A second one before the first is there, and an answer that comes meanwhile.
            v.tune.ask.update(cx, |b, cx| b.set("V(out,in)", cx));
            v.add_curve(w, cx);
            v.tune.no_answer();
            v.tune.ask.update(cx, |b, cx| b.set("V(in,out)*I(", cx));
        });
        settle(cx);
        assert!(curve(&v, cx, "V(in,out)").is_some() && curve(&v, cx, "V(out,in)").is_some());
        let left = v.update_in(cx, |v, w, cx| (v.tune.ask.read(cx).text().to_string(), v.tune.ask.read(cx).focus.is_focused(w)));
        assert_eq!(left, ("V(in,out)*I(".to_string(), true));
        // The same with one that cannot be drawn: its reason is not put beside another formula.
        v.update_in(cx, |v, w, cx| {
            v.tune.ask.update(cx, |b, cx| b.set("I(R9)", cx));
            v.add_curve(w, cx);
            v.tune.ask.update(cx, |b, cx| b.set("V(", cx));
        });
        settle(cx);
        assert!(v.read_with(cx, |v, _| v.tune.wrong.is_none() && v.notice.as_ref().is_some_and(|n| n.0.starts_with("I(R9) is not drawn: I(R9) is not in this run"))));
        assert_eq!(ask.read_with(cx, |b, _| b.text().to_string()), "V(");
    }

    /// At rest there is no curve to add one to, and the window says what to do.
    #[gpui::test]
    fn a_drawing_at_rest_says_where_curves_come_from(cx: &mut gpui::TestAppContext) {
        let (v, cx) = opened(cx, "divider");
        press(cx, "t");
        assert!(v.read_with(cx, |v, _| v.notice.as_ref().is_some_and(|n| n.0.contains("worked out at rest"))));
    }
    /// K keeps the run: its curves stay, dashed and named, while the circuit is another one. A limit sees this run only.
    #[gpui::test]
    fn a_kept_run_stays_dashed_beside_the_new_one(cx: &mut gpui::TestAppContext) {
        let (v, cx) = opened(cx, "rlc");
        add(&v, cx, "V(in,out)");
        v.update(cx, |v, cx| v.limits.text.clone().update(cx, |b, cx| b.set_by_automation("V(out) max <= 3 V", cx)));
        settle(cx);
        let was = curve(&v, cx, "V(out)").unwrap();
        press(cx, "k");
        let kept = curve(&v, cx, "V(out), before").unwrap();
        assert!(kept.dashed && kept.y == was.y && !was.dashed);
        assert!(curve(&v, cx, "V(in,out), before").is_some(), "an added curve is kept too");
        set(&v, cx, "R1", "200");
        press(cx, "f5");
        let now = curve(&v, cx, "V(out)").unwrap();
        assert!(now.y != was.y && curve(&v, cx, "V(out), before").unwrap().y == was.y);
        v.read_with(cx, |v, cx| {
            assert_eq!(v.tune.kept.as_ref().unwrap().words, "Before: R1 100. Now: R1 200.");
            let all = &v.chart.read(cx).curves;
            assert!(all.iter().all(|c| c.dashed == is_before(c)), "the kept run is always dashed, and says before");
            assert_eq!(before_of(all, &now).map(|c| c.name.to_string()).as_deref(), Some("V(out), before"));
            assert_eq!(v.limits.verdicts.len(), 1, "no limit is held against the kept run: {:?}", v.limits.verdicts);
        });
        // K again replaces it, and its chip takes it away.
        press(cx, "k");
        assert!(curve(&v, cx, "V(out), before").unwrap().y == now.y);
        let chip = cx.debug_bounds("drop-kept").expect("the chip of the kept run");
        cx.simulate_click(chip.center(), gpui::Modifiers::none());
        settle(cx);
        assert!(curve(&v, cx, "V(out), before").is_none() && v.read_with(cx, |v, _| v.tune.kept.is_none()));
    }

    #[gpui::test]
    fn a_kept_run_goes_with_another_kind_of_run_or_drawing(cx: &mut gpui::TestAppContext) {
        let (v, cx) = opened(cx, "rlc");
        press(cx, "k");
        v.update(cx, |v, cx| {
            let i = v.desk.sheet.parts().find(|(_, p)| p.name() == "V1").unwrap().0;
            if let Item::Part(p) = &mut v.desk.sheet.items[i] {
                p.set("Value2", "AC 1");
            }
            v.desk.set_command(".ac dec 10 1k 100k");
            v.changed(cx);
            v.run(Duration::ZERO, cx);
        });
        cx.executor().advance_clock(Duration::from_millis(10));
        cx.run_until_parked();
        v.read_with(cx, |v, _| {
            let said = v.notice.as_ref().map(|n| n.0.clone()).unwrap_or_default();
            assert!(v.tune.kept.is_none() && said.contains("it was over time, and this one is over frequency"), "{said}");
        });
        press(cx, "k");
        assert!(v.read_with(cx, |v, _| v.tune.kept.is_some()));
        open(&v, cx, "divider");
        assert!(v.read_with(cx, |v, _| v.tune.kept.is_none()));
    }
    fn value(v: &Entity<Volt>, cx: &mut gpui::VisualTestContext, name: &str) -> String {
        v.read_with(cx, |v, _| v.desk.sheet.parts().find(|(_, p)| p.name() == name).unwrap().1.value().to_string())
    }

    fn pick(v: &Entity<Volt>, cx: &mut gpui::VisualTestContext, name: &str) {
        v.update(cx, |v, cx| {
            let i = v.desk.sheet.parts().find(|(_, p)| p.name() == name).unwrap().0;
            v.desk.picked = [i].into();
            v.picked(cx);
        });
        settle(cx);
    }

    /// Puts the keyboard into the Value box.
    fn into_box(v: &Entity<Volt>, cx: &mut gpui::VisualTestContext) {
        v.update_in(cx, |v, w, cx| {
            let to = v.boxes.all.iter().find(|b| b.0 == "value").unwrap().1.read(cx).focus.clone();
            w.focus(&to, cx);
        });
        settle(cx);
    }

    /// Up and Down in the Value box and Alt+Up and Alt+Down on the sheet, each one step to undo, with the part still picked.
    #[gpui::test]
    fn the_arrows_step_a_value_and_undo_goes_back_one_at_a_time(cx: &mut gpui::TestAppContext) {
        let (v, cx) = opened(cx, "rlc");
        let first = v.read_with(cx, |v, _| v.desk.sheet.clone());
        pick(&v, cx, "R1");
        into_box(&v, cx);
        for (key, want) in [("up", "110"), ("up", "120"), ("down", "110"), ("shift-up", "113"), ("ctrl-z", "110"), ("ctrl-z", "120"), ("ctrl-shift-z", "110")] {
            press(cx, key);
            assert_eq!(value(&v, cx, "R1"), want, "{key}");
            let shown = v.read_with(cx, |v, cx| v.boxes.all.iter().find(|b| b.0 == "value").unwrap().1.read(cx).text().to_string());
            assert_eq!(shown, want, "the box after {key}");
        }
        assert!(v.read_with(cx, |v, _| v.answer.plots.is_empty()), "with live runs off a step clears the answer, as any change does");
        // The same on the sheet, where the keyboard is on no box.
        v.update_in(cx, |v, w, cx| w.focus(&v.focus.clone(), cx));
        for (key, want) in [("alt-up", "120"), ("alt-up", "130"), ("alt-down", "120"), ("ctrl-z", "130"), ("ctrl-z", "120"), ("ctrl-z", "110"), ("ctrl-z", "120"), ("ctrl-z", "110"), ("ctrl-z", "100")] {
            press(cx, key);
            assert_eq!(value(&v, cx, "R1"), want, "{key}");
        }
        assert!(v.read_with(cx, |v, _| v.desk.sheet == first && v.desk.picked.len() == 1));
    }

    /// A formula, a model and a drawing with nothing picked stay as they are, and the window says why.
    #[gpui::test]
    fn what_is_no_plain_number_is_not_stepped(cx: &mut gpui::TestAppContext) {
        let (v, cx) = opened(cx, "rectifier");
        let said = |v: &Entity<Volt>, cx: &mut gpui::VisualTestContext| v.read_with(cx, |v, _| v.notice.as_ref().map(|n| n.0.clone()).unwrap_or_default());
        press(cx, "alt-up");
        assert!(said(&v, cx).starts_with("Pick one part first"));
        pick(&v, cx, "D1");
        press(cx, "alt-up");
        assert!(said(&v, cx).starts_with("D1 has a model, 1N4007") && value(&v, cx, "D1") == "1N4007", "{}", said(&v, cx));
        pick(&v, cx, "V1");
        press(cx, "alt-up");
        assert!(said(&v, cx).starts_with("V1 has a formula or a waveform") && value(&v, cx, "V1") == "SINE(0 10 60)", "{}", said(&v, cx));
        set(&v, cx, "R1", "{R}");
        pick(&v, cx, "R1");
        press(cx, "alt-down");
        assert!(said(&v, cx).starts_with("R1 has a formula or a waveform, {R}") && value(&v, cx, "R1") == "{R}", "{}", said(&v, cx));
        assert!(!v.update(cx, |v, _| v.desk.undo()), "nothing was changed, so there is nothing to undo");
    }

    /// Ten presses, faster than a run: the answer at the end is that of the last value, and the kept run is still the first.
    #[gpui::test]
    fn fast_presses_end_on_the_answer_of_the_last_value(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| quarter_kit::settings::init("Voltage", crate::PAGES, cx));
        let (v, cx) = cx.add_window_view(|window, cx| Volt::new(None, window, cx));
        open(&v, cx, "rlc");
        let was = curve(&v, cx, "V(out)").unwrap();
        press(cx, "k");
        pick(&v, cx, "R1");
        for _ in 0..10 {
            cx.simulate_keystrokes("alt-up");
        }
        settle(cx);
        assert_eq!(value(&v, cx, "R1"), "270");
        let (sheet, answer) = v.read_with(cx, |v, _| (v.desk.sheet.clone(), v.answer.clone()));
        let own = voltage::work::work(&sheet, &v.read_with(cx, |v, _| v.title.clone()), None, &std::sync::atomic::AtomicBool::new(false));
        assert!(answer.plots == own.plots, "the answer is that of 270 ohm");
        assert!(curve(&v, cx, "V(out), before").unwrap().y == was.y);
        assert_eq!(v.read_with(cx, |v, _| v.tune.kept.as_ref().unwrap().words.clone()), "Before: R1 100. Now: R1 270.");
    }

    /// The letters are commands of a circuit only, and never while somebody types.
    #[gpui::test]
    fn the_keys_do_nothing_in_a_box_or_on_another_page(cx: &mut gpui::TestAppContext) {
        for id in ["view.add-curve", "view.keep-run", "edit.value-up", "edit.value-down"] {
            assert!(crate::state::offered(id, crate::state::Front::Circuit, false) && !crate::state::offered(id, crate::state::Front::Paper, true) && !crate::state::offered(id, crate::state::Front::Start, true), "{id}");
        }
        let (v, cx) = opened(cx, "rlc");
        pick(&v, cx, "R1");
        into_box(&v, cx);
        press(cx, "k");
        press(cx, "t");
        assert!(v.read_with(cx, |v, _| v.tune.kept.is_none()));
        assert!(v.update_in(cx, |v, w, cx| !v.tune.ask.read(cx).focus.is_focused(w)));
        v.update(cx, |v, _| v.home = true);
        v.update_in(cx, |v, w, cx| w.focus(&v.focus.clone(), cx));
        press(cx, "k");
        assert!(v.read_with(cx, |v, _| v.tune.kept.is_none()));
    }
}
