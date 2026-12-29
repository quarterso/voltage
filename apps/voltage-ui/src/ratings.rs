//! The Ratings tab: every part with what it takes in this run, held against what it can take. The ratings stand in the drawing
//! and change no result of the simulator, so typing one works out the table anew and not the circuit.

use std::path::Path;

use gpui::{AnyElement, Context, Entity, FontWeight, Role, SharedString, div, prelude::*, px};
use quarter_kit::FollowsFocus;
use quarter_kit::chart::si;
use quarter_kit::input::{Input, InputEvent};
use quarter_kit::{Kind, button, c};
use quarter_report::limits::Answer as Held;
use quarter_schematic::Item;
use quarter_shell::theme::Theme;
use voltage::stress::{self, Rating, Row, Table};
use voltage::work::{netlist_of, plain_name};

use crate::state::{Below, Trace, Volt};

/// So many rows are shown. The first line counts all of them.
const MOST: usize = 400;

pub struct Ratings {
    /// How much of a rating may be used, in percent.
    pub share: Entity<Input>,
    /// None while a run, or the table itself, is on its way.
    pub table: Option<Table>,
    /// The row that was pressed: the place of its part and what is rated.
    pub picked: Option<(usize, &'static str)>,
    /// Counts what makes a table out of date: the drawing, or a rating.
    pub ticket: u64,
}

impl Ratings {
    pub fn new(theme: &Theme, cx: &mut Context<Volt>) -> Ratings {
        let share = cx.new(|cx| {
            let mut i = Input::new("Such as 80", theme.clone(), cx);
            i.set(&share_text(stress::DERATE), cx);
            i
        });
        cx.subscribe(&share, |s: &mut Volt, _, e, cx| if matches!(e, InputEvent::Changed) { s.share_typed(cx) }).detach();
        Ratings { share, table: None, picked: None, ticket: 0 }
    }
}

/// 0.8 is "80" in the box.
fn share_text(share: f64) -> String {
    voltage::spread::percent_text(share).trim_end_matches(" %").to_string()
}

/// "I(X§U1)" of the simulator is "I(U1)" of the table.
fn same_curve(raw: &str, name: &str) -> bool {
    let two = raw.split_once('(').zip(name.split_once('('));
    two.is_some_and(|((a, x), (b, y))| a.eq_ignore_ascii_case(b) && plain_name(x).eq_ignore_ascii_case(plain_name(y)))
}

impl Volt {
    /// Takes the table away: it is of the drawing, or of the ratings, before a change.
    pub fn drop_ratings(&mut self, cx: &mut Context<Self>) {
        self.ratings.table = None;
        self.ratings.ticket += 1;
        // The box says what the drawing says, also after Undo and in another drawing.
        if let Ok(now) = stress::derate(&self.desk.sheet) {
            let same = stress::share(self.ratings.share.read(cx).text()).is_some_and(|v| (v - now).abs() < 1e-9);
            if !same {
                self.ratings.share.update(cx, |i, cx| i.set(&share_text(now), cx));
            }
        }
    }

    /// A rating is another one now. The circuit is the same and so is its answer: only the table is worked out again, and the
    /// netlist is written anew with the rating in it.
    pub fn rated(&mut self, cx: &mut Context<Self>) {
        self.drop_ratings(cx);
        cx.notify();
        self.hold_ratings(cx);
    }

    /// Holds the ratings against the answer that is there, away from the window.
    pub fn hold_ratings(&mut self, cx: &mut Context<Self>) {
        // A run under way brings its own table, and without an answer there is nothing to hold.
        if self.working || (self.answer.plots.is_empty() && self.answer.faults.is_empty()) {
            return;
        }
        let (mine, run) = (self.ratings.ticket, self.ticket);
        let (sheet, answer, title, dir) = (self.desk.sheet.clone(), self.answer.clone(), self.title.clone(), self.file.as_ref().and_then(|f| f.parent().map(Path::to_path_buf)));
        cx.spawn(async move |this, cx| {
            let (table, netlist) = cx.background_spawn(async move { (stress::table(&sheet, &answer), netlist_of(&sheet, &title, dir.as_deref())) }).await;
            this.update(cx, |s, cx| {
                if s.ratings.ticket == mine && s.ticket == run {
                    s.ratings.table = Some(table);
                    s.answer.netlist = netlist;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// The box of the share was typed in. It holds at once, and is one step to undo.
    fn share_typed(&mut self, cx: &mut Context<Self>) {
        let text = self.ratings.share.read(cx).text().to_string();
        let new = stress::share(&text).filter(|v| stress::derate(&self.desk.sheet) != Ok(*v));
        if new.is_some() {
            self.desk.step();
            stress::set_derate(&mut self.desk.sheet, &text);
            self.rated(cx);
        }
        cx.notify();
    }

    /// The part and the rating that a box at the right is for.
    pub fn rating_of(&self, key: &str) -> Option<(usize, &'static Rating)> {
        let i = self.boxes.about.filter(|_| self.boxes.form.is_none())?;
        let Item::Part(p) = self.desk.sheet.items.get(i)? else { return None };
        stress::ratings_of(p).iter().find(|r| r.key == key).map(|r| (i, r))
    }

    /// Picks the part of a row on the sheet, and shows the curves of the row with the cursor where it is worst. `go` opens the
    /// Curves tab too.
    pub fn show_rating(&mut self, i: usize, go: bool, cx: &mut Context<Self>) {
        let Some(row) = self.ratings.table.as_ref().and_then(|t| t.rows.get(i)).cloned() else { return };
        self.ratings.picked = Some((row.part, row.what));
        self.desk.picked = [row.part].into();
        self.picked(cx);
        let (names, unit): (Vec<String>, &'static str) = match self.plot() {
            Some(p) => (row.curves.iter().filter_map(|n| p.series.iter().map(|s| s.name.split(" [").next().unwrap_or(&s.name)).find(|s| same_curve(s, n)).map(String::from)).collect(), p.axis_unit),
            None => (vec![], ""),
        };
        for name in names {
            match self.traces.iter_mut().find(|t| t.name.eq_ignore_ascii_case(&name)) {
                Some(t) => t.on = true,
                None => self.traces.push(Trace { name, on: true }),
            }
        }
        self.draw_curves(cx);
        // The table can be of a run over another axis than the curves show.
        if let Some(stress::When::At(x, of)) = row.when
            && of == unit
        {
            self.chart.update(cx, |k, cx| {
                k.cursors = vec![x];
                cx.notify();
            });
        }
        if go {
            self.below = Below::Curves;
        }
        cx.notify();
    }

    /// The row that was pressed, if its part is still the one that is picked.
    fn picked_rating(&self) -> Option<usize> {
        let (part, what) = self.ratings.picked?;
        let one = self.desk.picked.len() == 1 && self.desk.picked.contains(&part);
        self.ratings.table.as_ref().filter(|_| one)?.rows.iter().position(|r| r.part == part && r.what == what)
    }

    /// The parts that are over a rating, for their red ring on the sheet.
    pub fn over_rating(&self) -> Vec<usize> {
        self.ratings.table.iter().flat_map(|t| &t.rows).filter(|r| r.answer == Held::Crossed).map(|r| r.part).collect()
    }

    pub fn ratings_page(&self, cx: &Context<Self>) -> AnyElement {
        let t = &self.theme;
        let quiet = |text: String| div().flex_none().text_size(px(quarter_kit::scale::LABEL)).text_color(c(t.ink_3)).child(text);
        // Of a drawing or a model that is not the one on the disk any more, no part passes.
        let gone = self.behind.answer_said();
        let gone = gone.as_ref();
        let table = self.ratings.table.as_ref().filter(|_| gone.is_none());
        let (words, ink) = table.map_or((String::new(), t.ink), |k| (k.headline(), if k.failed() > 0 { t.removed_ink } else { t.ink }));
        let unread = stress::share(self.ratings.share.read(cx).text()).is_none();
        let row = self.picked_rating().filter(|_| gone.is_none());
        let head = div().flex().flex_none().items_center().gap_2().px_2()
            .child(div().flex_1().min_w_0().font_weight(FontWeight::MEDIUM).text_color(c(ink)).child(words))
            .children(row.map(|i| button(t, "rating-curve", "Show its curve", Some("chart-line"), Kind::Quiet, cx.listener(move |s, _, _, cx| s.show_rating(i, true, cx))).debug_selector(|| "rating-curve".into())))
            .children(unread.then(|| quiet("Not written: over 0 and up to 100.".into()).text_color(c(t.changed_ink))))
            .child(div().flex_none().text_color(c(t.ink_2)).child("Use at most"))
            .child(div().flex_none().w(px(76.)).child(quarter_kit::pieces::field(t, self.ratings.share.clone(), "%", false)))
            .child(div().flex_none().text_color(c(t.ink_2)).child("of a rating"));
        let body = div().id("rating-rows").flex().flex_col().flex_1().min_h_0().overflow_y_scroll().follows_focus();
        let body = match table {
            None => {
                let say = match gone {
                    Some(why) => format!("Not checked: {why}"),
                    None if self.working || !self.answer.plots.is_empty() => "Calculating…".to_string(),
                    None => self.empty_says(),
                };
                body.child(div().p_2().text_color(c(t.ink_2)).child(say))
            }
            Some(k) => {
                let head = [(64., "Part"), (156., "What"), (100., "In this run"), (150., "When"), (84., "Rated"), (64., "Used"), (0., "Verdict")];
                let more = k.rows.len().saturating_sub(MOST);
                body.when(!k.rows.is_empty(), |d| d.child(quarter_kit::pieces::table_head(t, head.map(|(wide, word)| (wide, div().child(word).into_any_element())))))
                    .children(k.rows.iter().take(MOST).enumerate().map(|(i, r)| self.rating_row(k, i, r, row == Some(i), cx)))
                    .when(more > 0, |d| d.child(quiet(format!("And {more} more rows, which are counted in the first line.")).px_2().pt_1()))
                    .children(k.notes.iter().map(|n| quiet(n.clone()).px_2().pt_1().text_color(c(t.changed_ink))))
                    .when(!k.rows.is_empty() && k.blocked.is_none(), |d| d.child(quiet("Pick a row, then type the ratings from the data sheet at the right. Voltages and peak currents are held at their highest point, power and ripple as the mean of a run that repeats. Heat, pulses and ageing are not checked.".into()).whitespace_normal().px_2().pt_1()))
            }
        };
        div().id("ratings").flex().flex_col().flex_1().min_h_0().gap_1().p_2().child(head).child(body).into_any_element()
    }

    fn rating_row(&self, k: &Table, i: usize, r: &Row, on: bool, cx: &Context<Self>) -> AnyElement {
        let t = &self.theme;
        let (word, ink) = match &r.answer {
            Held::Held => ("PASS", t.added_ink),
            Held::Crossed => ("FAIL", t.removed_ink),
            Held::NotChecked(_) => ("Not checked", t.ink_3),
        };
        // What stops all of them stands once, in the first line.
        let why = if k.blocked.is_some() { String::new() } else { r.why(k.derate) };
        let number = |text: String| div().font_family(t.font_mono).text_size(px(quarter_kit::scale::LABEL)).child(text).into_any_element();
        let dash = || "–".to_string();
        let mut when = r.when.map_or_else(dash, |w| w.words());
        if let Some(step) = &r.step {
            when += &format!(", {step}");
        }
        let value = r.value.map_or_else(dash, |v| si(v, r.unit));
        let rated = r.rated.map_or_else(dash, |v| quarter_report::exact(v, r.unit));
        let used = r.used().map_or_else(dash, stress::percent);
        let name = SharedString::from(format!("{word}, {} {}: {value}, {when}. {why}", r.name, r.what));
        let line = quarter_kit::pieces::table_row(t, 0, [
            (64., number(plain_name(&r.name).to_string())),
            (156., div().child(r.what).into_any_element()),
            (100., number(value)),
            (150., div().text_color(c(t.ink_2)).child(when).into_any_element()),
            (84., number(rated)),
            (64., number(used)),
            (0., div().flex().gap_2().child(div().flex_none().font_weight(FontWeight::MEDIUM).text_color(c(ink)).child(word)).child(div().flex_1().min_w_0().whitespace_normal().line_clamp(3).text_size(px(quarter_kit::scale::LABEL)).text_color(c(t.ink_2)).child(why)).into_any_element()),
        ]);
        quarter_kit::reach(t, div().id(("rating-row", i))).debug_selector(move || format!("rating-row {i}")).role(Role::Button).aria_label(name).flex_none().rounded_lg().cursor_pointer()
            .when(on, |d| d.bg(c(t.surface_selected)))
            .when(!on, |d| d.hover(|h| h.bg(c(t.surface_hover))))
            .on_click(cx.listener(move |s, _, _, cx| s.show_rating(i, false, cx)))
            .child(line)
            .into_any_element()
    }
}

#[cfg(test)]
mod window_tests {
    use std::time::Duration;

    use super::*;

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

    fn part(v: &Volt, name: &str) -> usize {
        v.desk.sheet.parts().find(|(_, p)| p.name() == name).unwrap().0
    }

    fn row(v: &Volt, name: &str, what: &str) -> usize {
        v.ratings.table.as_ref().expect("a table").rows.iter().position(|r| r.name == name && r.what == what).unwrap()
    }

    fn write(v: &Entity<Volt>, cx: &mut gpui::VisualTestContext, key: &str, text: &str) {
        let b = v.read_with(cx, |v, _| v.boxes.all.iter().find(|b| b.0 == key).unwrap_or_else(|| panic!("no box {key}")).1.clone());
        b.update(cx, |b, cx| b.set_by_automation(text, cx));
        settle(cx);
    }

    /// The whole way of the guide on the half-wave rectifier: the table is there after the run, a row picks its part and puts
    /// the cursor at the peak, 10 V fails and 25 V passes, and no curve changes by it.
    #[gpui::test]
    fn the_rectifier_is_rated_in_the_window(cx: &mut gpui::TestAppContext) {
        let (v, cx) = opened(cx, "rectifier");
        v.update(cx, |v, cx| v.show_below(Below::Ratings, cx));
        settle(cx);
        let (at, before, plots) = v.read_with(cx, |v, _| {
            assert_eq!(v.ratings.table.as_ref().unwrap().headline(), "Nothing is checked: no part has a rating yet.");
            (row(v, "C1", "Voltage"), v.desk.sheet.clone(), v.answer.plots.clone())
        });
        v.update(cx, |v, cx| v.show_rating(at, false, cx));
        settle(cx);
        v.read_with(cx, |v, cx| {
            assert!(v.below == Below::Ratings);
            assert_eq!(v.desk.picked.iter().copied().collect::<Vec<_>>(), [part(v, "C1")]);
            assert!(v.traces.iter().any(|t| t.on && t.name == "I(C1)"));
            let peak = v.ratings.table.as_ref().unwrap().rows[at].at();
            assert_eq!(v.chart.read(cx).cursors.first().copied(), peak);
        });
        write(&v, cx, "V", "10");
        v.read_with(cx, |v, _| {
            let k = v.ratings.table.as_ref().expect("the table came back without a run");
            let r = &k.rows[0];
            assert_eq!((r.name.as_str(), r.what, r.answer.word()), ("C1", "Voltage", "FAIL"));
            assert!(r.why(k.derate).starts_with("about 9") && r.why(k.derate).ends_with("% of 10.0 V, and you allow 80 %"), "{}", r.why(k.derate));
            assert_eq!(v.over_rating(), [part(v, "C1")], "the red ring");
            assert!(v.answer.plots == plots, "no curve is another one");
            assert!(v.answer.netlist.contains("V=10"), "{}", v.answer.netlist);
        });
        click(cx, "rating-curve");
        assert!(v.read_with(cx, |v, _| v.below == Below::Curves));
        write(&v, cx, "V", "25");
        v.read_with(cx, |v, _| assert_eq!((v.over_rating(), v.ratings.table.as_ref().unwrap().failed()), (vec![], 0)));
        // No number is not written, and the drawing keeps what it had.
        write(&v, cx, "V", "a lot");
        v.update(cx, |v, _| {
            assert_eq!(v.desk.sheet.parts().find(|p| p.1.name() == "C1").unwrap().1.get("SpiceLine"), "V=25");
            assert!(v.desk.undo() && v.desk.undo());
            assert!(v.desk.sheet == before, "one step for each of the two");
        });
    }

    /// The share allowed is in the drawing, its box follows Undo and another drawing, and what is no percentage is not written.
    #[gpui::test]
    fn the_share_that_is_allowed_is_in_the_drawing(cx: &mut gpui::TestAppContext) {
        let (v, cx) = opened(cx, "rectifier");
        let set = |v: &Entity<Volt>, cx: &mut gpui::VisualTestContext, text: &str| {
            let b = v.read_with(cx, |v, _| v.ratings.share.clone());
            b.update(cx, |b, cx| b.set_by_automation(text, cx));
            settle(cx);
        };
        let now = |v: &Volt, cx: &gpui::App| (stress::derate(&v.desk.sheet).unwrap(), v.ratings.table.as_ref().map(|t| t.derate), v.ratings.share.read(cx).text().to_string());
        set(&v, cx, "50");
        assert_eq!(v.read_with(cx, |v, cx| now(v, cx)), (0.5, Some(0.5), "50".to_string()));
        set(&v, cx, "500");
        assert_eq!(v.read_with(cx, |v, cx| now(v, cx)), (0.5, Some(0.5), "500".to_string()));
        cx.simulate_keystrokes("ctrl-z");
        settle(cx);
        assert_eq!(v.read_with(cx, |v, cx| (now(v, cx).0, now(v, cx).2)), (0.8, "80".to_string()));
    }

    /// A change of the drawing takes the table away at once. With "Work it out while I draw" off it stays away until Run.
    #[gpui::test]
    fn a_changed_drawing_has_no_table_until_it_is_run(cx: &mut gpui::TestAppContext) {
        let (v, cx) = opened(cx, "divider");
        v.update(cx, |v, cx| {
            assert!(v.ratings.table.is_some());
            v.hold_ratings(cx);
            let i = part(v, "R2");
            if let Item::Part(p) = &mut v.desk.sheet.items[i] {
                p.set("Value", "1k");
            }
            v.changed(cx);
            assert!(v.ratings.table.is_none());
        });
        settle(cx);
        assert!(v.read_with(cx, |v, _| v.answer.plots.is_empty() == v.ratings.table.is_none()), "a late table never lands on a changed drawing");
        v.update(cx, |v, cx| v.run(Duration::ZERO, cx));
        settle(cx);
        assert!(v.read_with(cx, |v, _| v.ratings.table.is_some()));
    }

    /// The ratings of a transistor stand in a line of the sheet, and follow its name.
    #[gpui::test]
    fn a_transistor_is_rated_and_renamed(cx: &mut gpui::TestAppContext) {
        let (v, cx) = opened(cx, "mosfet-switch");
        v.update(cx, |v, cx| {
            v.desk.picked = [part(v, "M1")].into();
            v.picked(cx);
        });
        write(&v, cx, "Vds", "30");
        write(&v, cx, "Id", "5");
        assert!(v.read_with(cx, |v, _| v.desk.sheet.write().contains("* rating M1 Vds=30 Id=5")));
        write(&v, cx, "name", "M9");
        assert!(v.read_with(cx, |v, _| v.desk.sheet.write().contains("* rating M9 Vds=30 Id=5")));
    }
}
