//! The Worst case half of the Limits tab: the limits held with every resistor, capacitor and inductor at the ends of its
//! tolerance, and at random between them. The runs are made beside the window, and the drawing is not changed by them.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use gpui::{AnyElement, Context, Div, Entity, FontWeight, Role, SharedString, div, prelude::*, px};
use quarter_kit::FollowsFocus;
use quarter_kit::chart::Curve;
use quarter_kit::input::{Input, InputEvent};
use quarter_kit::{Kind, busy_mark, button, c, small_title};
use quarter_report::limits::Answer as Held;
use voltage::spread::{self, Check, Usual, Worst};
use voltage::work::{Answer, work};
use voltage::{measure, sim_check};

use crate::state::{Below, CUT, Trace, Volt, is_trace};

pub struct Spread {
    /// Worst case is in front in the Limits tab, and not As drawn.
    pub on: bool,
    /// The tolerances for resistors, capacitors and inductors that have none of their own, in percent.
    pub usual: [Entity<Input>; 3],
    /// How many runs are done, and how many there will be. No number yet: 0 of 0.
    pub running: Option<(usize, usize)>,
    pub result: Option<Worst>,
    /// Why there is no result, in words.
    pub refused: Option<String>,
    /// The row that was pressed, whose lowest and highest curves are shown.
    pub picked: Option<usize>,
    pub cases: Option<Cases>,
    /// The limits in the box when the check began.
    limits: String,
    stop: Arc<AtomicBool>,
    /// Counts what makes a check out of date: a late one never lands on another drawing, limit or tolerance.
    ticket: u64,
}

/// The two runs in which a limit had its lowest and its highest value, to draw their curves.
pub struct Cases {
    /// "t63", "V(out) max".
    pub of: String,
    /// "V(out) [temp=85]": with the step that it is of.
    pub place: String,
    pub low: Answer,
    pub high: Answer,
}

impl Spread {
    pub fn new(theme: &quarter_shell::theme::Theme, cx: &mut Context<Volt>) -> Spread {
        let start = Usual::default();
        let usual = [("Resistors", start.r), ("Capacitors", start.c), ("Inductors", start.l)].map(|(hint, at)| {
            let i = cx.new(|cx| {
                let mut i = Input::new(hint, theme.clone(), cx);
                i.set(spread::percent_text(at).trim_end_matches(" %"), cx);
                i
            });
            cx.subscribe(&i, |s: &mut Volt, _, e, cx| match e {
                InputEvent::Changed => {
                    s.drop_spread();
                    s.draw_curves(cx);
                    cx.notify();
                }
                InputEvent::Enter { .. } => s.run_spread(cx),
                _ => {}
            })
            .detach();
            i
        });
        Spread { on: false, usual, running: None, result: None, refused: None, picked: None, cases: None, limits: String::new(), stop: Arc::default(), ticket: 0 }
    }
}

impl Volt {
    /// Takes the worst case away, and stops one under way: the drawing, a limit or a tolerance is another one now.
    pub fn drop_spread(&mut self) {
        let k = &mut self.spread;
        k.stop.store(true, Ordering::Relaxed);
        k.stop = Arc::default();
        k.ticket += 1;
        (k.running, k.result, k.refused, k.picked, k.cases) = (None, None, None, None, None);
    }

    /// The same when the limits in the box are not those that the check began with.
    pub fn drop_spread_of_other_limits(&mut self, text: &str) {
        let k = &self.spread;
        if (k.running.is_some() || k.result.is_some() || k.refused.is_some()) && k.limits != text {
            self.drop_spread();
        }
    }

    /// The tolerances of the three boxes, or which of them is no percentage.
    fn usual(&self, cx: &gpui::App) -> Result<Usual, String> {
        let read = |k: usize, what: &str| spread::percent(self.spread.usual[k].read(cx).text()).ok_or_else(|| format!("The tolerance for {what} is a percentage from 0 to under 100, such as 5."));
        Ok(Usual { r: read(0, "resistors")?, c: read(1, "capacitors")?, l: read(2, "inductors")? })
    }

    /// Holds the limits with every part at the ends of its tolerance. The runs are made one after the other beside the window,
    /// which counts them and can stop between two.
    pub fn run_spread(&mut self, cx: &mut Context<Self>) {
        self.drop_spread();
        (self.below, self.spread.on) = (Below::Limits, true);
        self.draw_curves(cx);
        cx.notify();
        let text = self.limits.text.read(cx).text().to_string();
        self.spread.limits.clone_from(&text);
        if self.cut {
            self.spread.refused = Some(format!("Not checked: {CUT}. Open the whole file, or save this one if it is whole."));
            return;
        }
        // The drawing or its limits file changed on the disk and is not read in.
        if let Some(why) = self.behind.said() {
            self.spread.refused = Some(format!("Not checked: {why}"));
            return;
        }
        let usual = match self.usual(cx) {
            Ok(u) => u,
            Err(why) => {
                self.spread.refused = Some(why);
                return;
            }
        };
        self.spread.running = Some((0, 0));
        let (ticket, stop) = (self.spread.ticket, self.spread.stop.clone());
        let (sheet, title, dir) = (self.desk.sheet.clone(), self.title.clone(), self.file.as_ref().and_then(|f| f.parent().map(Path::to_path_buf)));
        // The file beside the drawing has limits that were not read here: it is not all checked.
        let other = usize::from(self.limits.other);
        cx.spawn(async move |this, cx| {
            let begun = cx
                .background_spawn(async move {
                    let (all, bad) = sim_check::read_lines(&text);
                    Check::new(sheet, title, dir.as_deref(), all.all, bad.len() + other, usual)
                })
                .await;
            let mut check = match begun {
                Ok(c) => c,
                Err(why) => {
                    this.update(cx, |s, cx| {
                        if s.spread.ticket == ticket {
                            (s.spread.running, s.spread.refused) = (None, Some(why));
                            cx.notify();
                        }
                    })
                    .ok();
                    return;
                }
            };
            loop {
                let at = check.progress();
                let still = this.update(cx, |s, cx| {
                    let still = s.spread.ticket == ticket;
                    if still {
                        s.spread.running = Some(at);
                        cx.notify();
                    }
                    still
                });
                if !still.unwrap_or(false) {
                    return;
                }
                let flag = stop.clone();
                let (back, more) = cx
                    .background_spawn(async move {
                        let mut check = check;
                        let more = check.next(&flag);
                        (check, more)
                    })
                    .await;
                check = back;
                if !more {
                    break;
                }
            }
            let result = check.finish();
            this.update(cx, |s, cx| {
                if s.spread.ticket == ticket {
                    (s.spread.running, s.spread.result) = (None, Some(result));
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// Stops the check after the run under way. What failed by then stands, and the rest is Not checked.
    pub fn stop_spread(&mut self, cx: &mut Context<Self>) {
        self.spread.stop.store(true, Ordering::Relaxed);
        cx.notify();
    }

    /// Shows the curves of a limit as drawn, with those of its lowest and highest run dashed.
    pub fn show_case(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(w) = &self.spread.result else { return };
        let Some(row) = w.rows.get(i) else { return };
        let (Some(low), Some(high)) = (row.lowest.clone(), row.highest.clone()) else { return };
        let (vary, of, place) = (w.parts.vary.clone(), row.of(), row.place.clone());
        self.spread.picked = Some(i);
        // The runs of the row that was pressed before are not needed any more.
        self.spread.stop.store(true, Ordering::Relaxed);
        self.spread.stop = Arc::default();
        let (ticket, stop) = (self.spread.ticket, self.spread.stop.clone());
        let (sheet, title, dir) = (self.desk.sheet.clone(), self.title.clone(), self.file.as_ref().and_then(|f| f.parent().map(Path::to_path_buf)));
        cx.spawn(async move |this, cx| {
            let (low, high) = cx
                .background_spawn(async move {
                    let one = |ends: &[f64]| work(&spread::copy(&sheet, &vary, ends), &title, dir.as_deref(), &stop);
                    (one(&low.1), one(&high.1))
                })
                .await;
            this.update(cx, |s, cx| {
                if s.spread.ticket == ticket && s.spread.picked == Some(i) {
                    s.case_worked_out(Cases { of, place, low, high }, cx);
                }
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn case_worked_out(&mut self, k: Cases, cx: &mut Context<Self>) {
        let Some(p) = k.low.plots.iter().rev().find(|p| p.x.len() > 1) else {
            return self.say(format!("{} is a value at rest, so it has no curve. Its lowest and highest are in the table.", k.of), true, cx);
        };
        // The curve that the limit is about is shown, whatever else is.
        for name in spread::curves_for(&k.low.netlist, &k.place) {
            let Some(name) = p.series.iter().find(|s| is_trace(&s.name, &name)).map(|s| s.name.split(" [").next().unwrap_or(&s.name).to_string()) else { continue };
            match self.traces.iter_mut().find(|t| t.name.eq_ignore_ascii_case(&name)) {
                Some(t) => t.on = true,
                None => self.traces.push(Trace { name, on: true }),
            }
        }
        self.spread.cases = Some(k);
        self.below = Below::Curves;
        // After a change that was not worked out there is no curve as drawn to compare with.
        if self.answer.plots.is_empty() && !self.working {
            self.run(Duration::ZERO, cx);
        }
        self.draw_curves(cx);
        cx.notify();
    }

    /// Takes the dashed curves of the lowest and the highest run away.
    pub fn drop_cases(&mut self, cx: &mut Context<Self>) {
        self.spread.cases = None;
        self.draw_curves(cx);
        cx.notify();
    }

    /// The dashed curves of the lowest and the highest run, for the traces that are shown over the same axis.
    pub fn case_curves(&self, title: &str) -> Vec<Curve> {
        let Some(k) = &self.spread.cases else { return vec![] };
        // With .step only the step that the limit was of.
        let step = k.place.split_once(" [").map(|s| s.1);
        let mut out = vec![];
        for (word, a, ink) in [("lowest", &k.low, self.theme.ink_3), ("highest", &k.high, self.theme.ink_2)] {
            let Some(p) = a.plots.iter().rev().find(|p| p.x.len() > 1 && p.title == title) else { continue };
            let curves = a.curves_of(p);
            for t in self.traces.iter().filter(|t| t.on) {
                for (name, own, s) in curves.iter().filter(|x| is_trace(&x.0, &t.name) && step.is_none_or(|w| x.0.ends_with(w) || !x.0.contains(" ["))) {
                    let (unit, y) = if s.imag.is_empty() { (s.unit, s.values.clone()) } else { ("dB", measure::decibels(&s.values, &s.imag)) };
                    let run = if own.curve < own.x.len() { own.curve } else { 0 };
                    out.push(Curve { name: format!("{}, {word} {}", voltage::work::plain_name(name), k.of).into(), unit, ink: c(ink), x: std::rc::Rc::new(own.x.clone()), y: std::rc::Rc::new(y), run, dashed: true });
                }
            }
        }
        out
    }

    /// Puts the values that are worst for the row that is shown on the sheet, as one step.
    pub fn keep_worst(&mut self, cx: &mut Context<Self>) {
        let found = self.spread.picked.zip(self.spread.result.as_ref()).and_then(|(i, w)| {
            let r = w.rows.get(i)?;
            Some((r.worst.as_ref()?.1.clone(), w.parts.vary.clone(), r.of()))
        });
        let Some((ends, vary, of)) = found else { return };
        let sheet = spread::keep(&self.desk.sheet, &vary, &ends);
        if sheet == self.desk.sheet {
            return self.say(format!("The values on the sheet are the worst for {of} already."), true, cx);
        }
        self.desk.step();
        self.desk.sheet = sheet;
        self.picked(cx);
        self.changed(cx);
        self.say(format!("The values that are worst for {of} are on the sheet. Undo takes them back."), true, cx);
    }

    /// The two words over the Limits tab: the limits as drawn, or in the worst case.
    pub fn spread_track(&self, cx: &Context<Self>) -> gpui::Stateful<Div> {
        let on = usize::from(self.spread.on);
        let me = cx.entity().downgrade();
        quarter_kit::pieces::text_segments(&self.theme, "limits-how", &["As drawn", "Worst case"], on, on as f32, 84., move |i, _, cx| {
            _ = me.update(cx, |s, cx| {
                s.spread.on = i == 1;
                cx.notify();
            });
        })
    }

    /// What stands in the head of the curves while the lowest and the highest run are drawn.
    pub fn cases_head(&self, cx: &Context<Self>) -> Option<Div> {
        let t = &self.theme;
        let k = self.spread.cases.as_ref()?;
        Some(
            div().flex().flex_none().items_center().gap_1()
                .child(quarter_kit::reach(t, div().id("cases-x")).role(Role::Button).aria_label(SharedString::from(format!("Hide the lowest and highest {}", k.of))).flex().flex_none().items_center().gap_1p5().h(px(22.)).px_2().rounded_full().cursor_pointer().bg(c(quarter_kit::tokens::colour(t, "fill"))).text_size(px(quarter_kit::scale::NOTE)).child(format!("Lowest and highest {}", k.of)).child(quarter_kit::icon("x", 11., c(t.ink_3))).on_click(cx.listener(|s, _, _, cx| s.drop_cases(cx))))
                .child(button(t, "keep-worst", "Keep these values", None, Kind::Quiet, cx.listener(|s, _, _, cx| s.keep_worst(cx))).h(px(26.)).text_size(px(quarter_kit::scale::LABEL)).debug_selector(|| "keep-worst".into())),
        )
    }

    /// The Worst case page: the tolerances at the left, what became of each limit at the right.
    pub fn worst_page(&self, cx: &Context<Self>) -> AnyElement {
        div().id("worst").flex().flex_1().min_h_0().gap_3().p_2().child(self.tolerances(cx)).child(self.worst_results(cx)).into_any_element()
    }

    fn tolerances(&self, cx: &Context<Self>) -> Div {
        let t = &self.theme;
        let quiet = |text: String| div().flex_none().text_size(px(quarter_kit::scale::NOTE)).text_color(c(t.ink_3)).child(text);
        // A box that is no percentage is said below, and the parts are listed with the others.
        let (usual, wrong) = match self.usual(cx) { Ok(u) => (u, None), Err(e) => (Usual::default(), Some(e)) };
        let parts = spread::parts(&self.desk.sheet, usual);
        let boxes = [("R", 0usize), ("C", 1), ("L", 2)].map(|(word, k)| {
            div().flex().flex_none().items_center().gap_1()
                .child(div().text_color(c(t.ink_2)).child(word))
                .child(div().w(px(70.)).child(quarter_kit::pieces::field(t, self.spread.usual[k].clone(), "%", false)))
        });
        const MOST: usize = 300;
        let rows = parts.vary.iter().take(MOST).enumerate().map(|(i, v)| {
            let (part, text) = (v.part, format!("{} {}", spread::percent_text(v.tol), if v.own { "in the drawing" } else { "" }));
            let on = self.desk.picked.len() == 1 && self.desk.picked.contains(&part);
            quarter_kit::reach(t, div().id(("tolerance", i))).role(Role::Button).aria_label(SharedString::from(format!("Pick {}, {text}", v.name))).flex().flex_none().items_center().gap_2().h(px(24.)).px_2().rounded_md().cursor_pointer().text_size(px(quarter_kit::scale::LABEL)).when(on, |d| d.bg(c(t.surface_selected))).when(!on, |d| d.hover(|h| h.bg(c(t.surface_hover))))
                .child(div().flex_1().min_w_0().truncate().font_family(t.font_mono).child(v.name.clone()))
                .child(div().flex_none().text_color(c(if v.own { t.ink } else { t.ink_3 })).child(text))
                .on_click(cx.listener(move |s, _, _, cx| {
                    if s.desk.is_deck() {
                        return s.deck_line(part, cx);
                    }
                    s.desk.picked = [part].into();
                    s.picked(cx);
                }))
        });
        let more = parts.vary.len().saturating_sub(MOST);
        div().flex().flex_col().flex_none().w(px(276.)).min_h_0().gap_1()
            .child(small_title(t, "Tolerances"))
            .child(div().flex().flex_none().gap_2().children(boxes))
            .child(quiet(if self.desk.is_deck() { "Used where the part has no tolerance of its own. Write tol=5 behind its value to give it one.".into() } else { "Used where the part has no tolerance of its own. Pick a part to give it one, at the right.".into() }))
            .children(wrong.map(|w| quiet(w).text_color(c(t.changed_ink))))
            .child(div().id("tolerance-list").flex().flex_col().flex_1().min_h_0().overflow_y_scroll().follows_focus()
                .children(rows)
                .when(more > 0, |d| d.child(quiet(format!("And {more} more parts, which are varied too.")).px_2()))
                .children(parts.unread.iter().map(|u| quiet(format!("{u}.")).px_2().pt_1().text_color(c(t.changed_ink))))
                .when(!parts.still.is_empty(), |d| d.child(quiet(parts.still_words()).px_2().pt_1())))
    }

    fn worst_results(&self, cx: &Context<Self>) -> Div {
        let t = &self.theme;
        let head = match self.spread.running {
            Some((at, of)) => {
                let count = if of == 0 { "Reading the drawing…".to_string() } else { format!("Run {} of {of}", (at + 1).min(of)) };
                div().flex().flex_none().items_center().gap_2()
                    .child(busy_mark("voltage", 15., c(t.action), cx))
                    .child(div().flex_1().child(count))
                    .child(button(t, "stop-worst", "Stop", Some("square"), Kind::Quiet, cx.listener(|s, _, _, cx| s.stop_spread(cx))).debug_selector(|| "stop-worst".into()))
            }
            None => {
                let (words, ink) = match &self.spread.result {
                    Some(w) => (w.headline(), if w.failed() > 0 { t.removed_ink } else { t.ink }),
                    None => (String::new(), t.ink),
                };
                div().flex().flex_none().items_center().gap_2()
                    .child(div().flex_1().min_w_0().font_weight(FontWeight::MEDIUM).text_color(c(ink)).child(words))
                    .child(button(t, "run-worst", self.tip("Run worst case", "run.all", cx), Some("play"), Kind::Quiet, cx.listener(|s, _, _, cx| s.run_spread(cx))).debug_selector(|| "run-worst".into()))
            }
        };
        let quiet = |text: String| div().flex_none().px_2().text_size(px(quarter_kit::scale::LABEL)).text_color(c(t.ink_3)).child(text);
        let body = div().id("worst-rows").flex().flex_col().flex_1().min_h_0().overflow_y_scroll().follows_focus();
        let body = match (&self.spread.result, &self.spread.refused) {
            (Some(w), _) => body
                .child(quiet(w.how()))
                .children(w.yield_words().map(|y| quiet(y).text_color(c(t.ink_2))))
                .children((!w.parts.still.is_empty()).then(|| quiet(w.parts.still_words())))
                .child(quarter_kit::pieces::table_head(t, [(104., "Verdict"), (0., "Limit"), (88., "As drawn"), (88., "Lowest"), (88., "Highest")].map(|(wide, word)| (wide, div().child(word).into_any_element()))).mt_1())
                .children(w.rows.iter().enumerate().map(|(i, r)| self.worst_row(w, i, r, cx))),
            (None, Some(why)) => body.child(div().p_2().text_color(c(t.changed_ink)).child(why.clone())),
            (None, None) if self.spread.running.is_some() => body.child(quiet("The drawing is not changed by this. You can go on working: a change of the drawing, a limit or a tolerance ends the check.".into())),
            (None, None) => {
                let (written, unread) = spread::limits_of(&self.desk.sheet, 0);
                let none = written.is_empty() && unread.is_empty() && self.limits.text.read(cx).text().trim().is_empty();
                body.child(div().p_2().text_color(c(t.ink_3)).child(if none { spread::NO_LIMIT } else { "Do the limits still hold when the parts are off by their tolerance? Each part goes to both of its ends, then the parts that matter most in every combination, then all of them at random. The drawing is not changed." }))
            }
        };
        div().flex().flex_col().flex_1().min_w_0().min_h_0().gap_1().child(head).child(body)
    }

    fn worst_row(&self, w: &Worst, i: usize, r: &spread::Row, cx: &Context<Self>) -> AnyElement {
        let t = &self.theme;
        let (word, ink) = match &r.answer {
            Held::Held => ("PASS", t.added_ink),
            Held::Crossed => ("FAIL", t.removed_ink),
            Held::NotChecked(_) => ("Not checked", t.ink_3),
        };
        let number = |v: Option<f64>, over: bool| div().font_family(t.font_mono).text_size(px(quarter_kit::scale::LABEL)).text_color(c(if over { t.removed_ink } else { t.ink })).child(v.map_or_else(|| "–".to_string(), |v| r.number(v))).into_any_element();
        let line = quarter_kit::pieces::table_row(t, 0, [
            (104., div().font_weight(FontWeight::MEDIUM).text_color(c(ink)).child(word).into_any_element()),
            (0., div().whitespace_normal().line_clamp(3).child(div().font_family(t.font_mono).text_size(px(quarter_kit::scale::LABEL)).child(format!("{} {}", r.of(), r.range()))).into_any_element()),
            (88., number(r.drawn, r.drawn_answer == Some(Held::Crossed))),
            (88., number(r.lowest.as_ref().map(|l| l.0), false)),
            (88., number(r.highest.as_ref().map(|h| h.0), false)),
        ]);
        let moved = r.moved_words(&w.parts.vary);
        let mut under = match &r.answer {
            Held::NotChecked(why) => why.clone(),
            Held::Crossed => format!("Failed in {} of {} runs. Worst at {}.", r.failed, w.runs, r.worst_with),
            Held::Held => format!("Held in all {} runs. Closest to its limit at {}.", w.runs, r.worst_with),
        };
        if !moved.is_empty() {
            under += &format!(" Moved by {moved}.");
        }
        let can = r.lowest.is_some();
        let on = self.spread.picked == Some(i);
        let name = SharedString::from(format!("{word}, {} {}. {under}", r.of(), r.range()));
        quarter_kit::reach(t, div().id(("worst-row", i))).debug_selector(move || format!("worst-row {i}")).role(Role::Button).aria_label(name).flex().flex_col().flex_none().rounded_lg()
            .when(on, |d| d.bg(c(t.surface_selected)))
            .when(can, |d| d.cursor_pointer().on_click(cx.listener(move |s, _, _, cx| s.show_case(i, cx))))
            .when(can && !on, |d| d.hover(|h| h.bg(c(t.surface_hover))))
            .child(line)
            .child(div().px_3().pb_1().text_size(px(quarter_kit::scale::LABEL)).text_color(c(t.ink_2)).child(under))
            .into_any_element()
    }
}

#[cfg(test)]
mod window_tests {
    use super::*;
    use quarter_schematic::Item;

    fn opened<'a>(cx: &'a mut gpui::TestAppContext, id: &str) -> (Entity<Volt>, &'a mut gpui::VisualTestContext) {
        cx.update(|cx| quarter_kit::settings::init("Voltage", &[], cx));
        let (v, cx) = cx.add_window_view(|window, cx| Volt::new(None, window, cx));
        let sample = voltage::samples::SAMPLES.iter().find(|s| s.id == id).unwrap();
        v.update(cx, |v, cx| v.open_sample(sample, cx));
        settle(cx);
        (v, cx)
    }

    fn settle(cx: &mut gpui::VisualTestContext) {
        cx.executor().advance_clock(Duration::from_secs(5));
        cx.run_until_parked();
    }

    fn click(cx: &mut gpui::VisualTestContext, id: &'static str) {
        let place = cx.debug_bounds(id).unwrap_or_else(|| panic!("{id} is not in the window"));
        cx.simulate_click(place.center(), gpui::Modifiers::none());
        settle(cx);
    }

    /// The whole way of the guide: the word Worst case, the run, the failing row, its curves, and its values on the sheet with
    /// one step back. By hand t63 is 0.891 to 1.111 ms.
    #[gpui::test]
    fn the_worked_example_fails_in_the_worst_case_and_its_values_go_on_the_sheet(cx: &mut gpui::TestAppContext) {
        let (v, cx) = opened(cx, "rc-limits");
        v.update(cx, |v, cx| v.show_below(Below::Limits, cx));
        settle(cx);
        click(cx, "segment Worst case");
        let before = v.read_with(cx, |v, _| v.desk.sheet.clone());
        click(cx, "run-worst");
        let at = v.read_with(cx, |v, _| {
            assert!(v.spread.running.is_none() && v.desk.sheet == before, "the drawing is not changed");
            let w = v.spread.result.as_ref().expect("a result");
            let at = w.rows.iter().position(|r| r.place == "t63").unwrap();
            assert_eq!((w.rows[at].answer.word(), w.rows[at].worst_with.as_str()), ("FAIL", "R1 +1 %, C1 +10 %"));
            at
        });
        v.update(cx, |v, cx| v.show_case(at, cx));
        settle(cx);
        v.read_with(cx, |v, cx| {
            assert!(v.below == Below::Curves);
            let names: Vec<String> = v.chart.read(cx).curves.iter().map(|c| format!("{} {}", c.name, c.dashed)).collect();
            assert_eq!(names, ["V(out) false", "V(out), lowest t63 true", "V(out), highest t63 true"]);
        });
        click(cx, "keep-worst");
        v.update(cx, |v, _| {
            let value = |n: &str| v.desk.sheet.parts().find(|p| p.1.name() == n).unwrap().1.value().to_string();
            assert_eq!((value("R1"), value("C1")), ("1.01k".to_string(), "1.1u".to_string()));
            assert!(v.spread.result.is_none() && v.spread.cases.is_none(), "it was of the drawing before");
            assert!(v.desk.undo());
            assert!(v.desk.sheet == before, "one step back");
        });
    }

    /// Any change takes the result away at once, and a check under way never lands on what came after it.
    #[gpui::test]
    fn a_late_check_never_lands_on_a_changed_drawing(cx: &mut gpui::TestAppContext) {
        let (v, cx) = opened(cx, "divider");
        let limit = |v: &mut Volt, text: &str, cx: &mut Context<Volt>| {
            v.limits.text.update(cx, |a, cx| a.set(text, cx));
            v.hold_limits(cx);
        };
        v.update(cx, |v, cx| {
            limit(v, "V(out) value 6.8..7 V", cx);
            v.run_spread(cx);
            assert!(v.spread.running.is_some());
            let i = v.desk.sheet.parts().find(|(_, p)| p.name() == "R2").unwrap().0;
            if let Item::Part(p) = &mut v.desk.sheet.items[i] {
                p.set("Value", "1k");
            }
            v.changed(cx);
            assert!(v.spread.running.is_none());
        });
        settle(cx);
        assert!(v.read_with(cx, |v, _| v.spread.result.is_none()));
        // A result goes with the limit that it was of, and with the tolerance.
        v.update(cx, |v, cx| v.run_spread(cx));
        settle(cx);
        v.update(cx, |v, cx| {
            assert!(v.spread.result.is_some());
            limit(v, "V(out) value 6.9..7 V", cx);
            assert!(v.spread.result.is_none());
            v.run_spread(cx);
        });
        settle(cx);
        v.update(cx, |v, cx| {
            assert!(v.spread.result.is_some());
            let r = v.spread.usual[0].clone();
            r.update(cx, |i, cx| i.set_by_automation("5", cx));
        });
        settle(cx);
        assert!(v.read_with(cx, |v, _| v.spread.result.is_none()));
    }

    #[gpui::test]
    fn a_stopped_check_and_a_drawing_without_a_limit_give_no_pass(cx: &mut gpui::TestAppContext) {
        let (v, cx) = opened(cx, "divider");
        v.update(cx, |v, cx| v.run_spread(cx));
        settle(cx);
        assert_eq!(v.read_with(cx, |v, _| v.spread.refused.clone()).as_deref(), Some(spread::NO_LIMIT));
        v.update(cx, |v, cx| {
            v.limits.text.update(cx, |a, cx| a.set("V(out) value 6..7 V", cx));
            v.run_spread(cx);
            v.stop_spread(cx);
        });
        settle(cx);
        v.read_with(cx, |v, _| {
            let w = v.spread.result.as_ref().unwrap();
            assert!(w.stopped && w.headline().contains("Stopped after"), "{}", w.headline());
            assert!(w.rows.iter().all(|r| r.answer != Held::Held));
        });
    }

    /// The tolerance typed at the right is LTspice's own `tol=` in the drawing, and the box of the whole line follows.
    #[gpui::test]
    fn a_tolerance_is_typed_into_the_drawing(cx: &mut gpui::TestAppContext) {
        let (v, cx) = opened(cx, "divider");
        let text = |v: &Volt, key: &str, cx: &gpui::App| v.boxes.all.iter().find(|b| b.0 == key).unwrap().1.read(cx).text().to_string();
        let line = |v: &Volt| v.desk.sheet.parts().find(|p| p.1.name() == "R1").unwrap().1.get("SpiceLine").to_string();
        let write = |v: &Entity<Volt>, cx: &mut gpui::VisualTestContext, t: &str| {
            let b = v.read_with(cx, |v, _| v.boxes.all.iter().find(|b| b.0 == "tol").unwrap().1.clone());
            b.update(cx, |b, cx| b.set_by_automation(t, cx));
            settle(cx);
        };
        v.update(cx, |v, cx| {
            let i = v.desk.sheet.parts().find(|(_, p)| p.name() == "R1").unwrap().0;
            v.desk.picked = [i].into();
            v.picked(cx);
        });
        write(&v, cx, "5");
        v.read_with(cx, |v, cx| assert_eq!((line(v), text(v, "more", cx)), ("tol=5".to_string(), "tol=5".to_string())));
        write(&v, cx, "five");
        assert_eq!(v.read_with(cx, |v, _| line(v)), "tol=5", "no percentage is not written");
        write(&v, cx, "");
        assert_eq!(v.read_with(cx, |v, _| line(v)), "");
    }

    #[gpui::test]
    fn the_key_of_all_tests_runs_the_worst_case_of_a_circuit(cx: &mut gpui::TestAppContext) {
        let (v, cx) = opened(cx, "rc-limits");
        cx.simulate_keystrokes("shift-f5");
        settle(cx);
        assert!(v.read_with(cx, |v, _| v.below == Below::Limits && v.spread.on && v.spread.result.is_some()));
    }
}
