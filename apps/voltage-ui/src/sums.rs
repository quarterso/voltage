//! The calculators: pick one at the left, write the numbers, and the answer follows with every key. What was written
//! stays until the window is closed, so two of them can be used in turn.

use std::collections::HashMap;

use gpui::{Context, Div, Entity, FontWeight, Role, SharedString, div, prelude::*, px, relative};
use quarter_units::typed::{COMMA, two_ways};
use quarter_kit::FollowsFocus;
use quarter_kit::input::{Input, InputEvent};
use quarter_kit::{c, icon, icon_button, small_title};
use voltage::calc::{ALL, Calc, Field, Verdict, short, shown};

use crate::state::Volt;

pub struct Sums {
    at: &'static Calc,
    find: Entity<Input>,
    /// The boxes of each one that was open.
    boxes: HashMap<&'static str, Vec<Entity<Input>>>,
}

/// What outlives the page: the calculator that was in front, and the boxes of each one that was open.
#[derive(Default)]
pub struct Kept {
    at: Option<&'static Calc>,
    boxes: HashMap<&'static str, Vec<Entity<Input>>>,
}

impl Kept {
    pub fn dress(&self, t: &quarter_shell::theme::Theme, cx: &mut Context<Volt>) {
        for i in self.boxes.values().flatten() {
            i.update(cx, |i, _| i.theme = t.clone());
        }
    }
}

impl Sums {
    pub fn dress(&self, t: &quarter_shell::theme::Theme, cx: &mut Context<Volt>) {
        for i in self.boxes.values().flatten().chain([&self.find]) {
            i.update(cx, |i, _| i.theme = t.clone());
        }
    }
}

/// "3.3", "4k7", "100n", "0,3 mm": as people write it. The unit may stand there too.
fn number(s: &str, f: &Field) -> Option<f64> {
    // "10,000" is ten thousand to one person, and ten to another.
    if two_ways(s) {
        return None;
    }
    voltage::calc::read(f, &s.replace(',', "."))
}

impl Volt {
    pub fn open_sums(&mut self, cx: &mut Context<Self>) {
        if self.sums.take().is_none() {
            let theme = self.theme.clone();
            let find = cx.new(|cx| Input::new("Find", theme, cx));
            cx.subscribe(&find, |_, _, e, cx| if matches!(e, InputEvent::Changed) { cx.notify() }).detach();
            self.sums = Some(Sums { at: &ALL[0], find, boxes: self.sums_kept.boxes.clone() });
            self.pick_sum(self.sums_kept.at.unwrap_or(&ALL[0]), cx);
        }
        self.notice = None;
        cx.notify();
    }

    fn pick_sum(&mut self, k: &'static Calc, cx: &mut Context<Self>) {
        let theme = self.theme.clone();
        let Some(s) = &mut self.sums else { return };
        s.at = k;
        let boxes = s.boxes.entry(k.id).or_insert_with(|| k.fields.iter().map(|f| {
            let theme = theme.clone();
            let i = cx.new(|cx| { let mut i = Input::new("", theme, cx); i.set(&shown(f, f.at), cx); i });
            cx.subscribe(&i, |_, _, e, cx| if matches!(e, InputEvent::Changed) { cx.notify() }).detach();
            i
        }).collect()).clone();
        self.sums_kept.boxes.insert(k.id, boxes);
        self.sums_kept.at = Some(k);
        cx.notify();
    }

    pub fn sums_page(&self, s: &Sums, cx: &Context<Self>) -> Div {
        let t = &self.theme;
        let text = s.find.read(cx).text().trim().to_lowercase();
        let mut group = "";
        let mut rows = vec![];
        for k in ALL.iter().filter(|k| text.is_empty() || [k.title, k.also, k.group].iter().any(|x| x.to_lowercase().contains(&text))) {
            if k.group != group {
                group = k.group;
                rows.push(div().px_2().pt_3().pb_1().child(small_title(t, group)).into_any_element());
            }
            let on = std::ptr::eq(k, s.at);
            rows.push(quarter_kit::reach(t, div().id(k.id)).role(Role::ListItem).aria_label(k.title).aria_selected(on).flex().flex_none().items_center().h(px(28.)).px_2().mx_1().rounded_md().cursor_pointer().when(on, |d| d.bg(c(t.surface_selected)).font_weight(FontWeight::MEDIUM)).when(!on, |d| d.hover(|h| h.bg(c(t.surface_hover)))).child(div().truncate().child(k.title)).on_click(cx.listener(move |s, _, _, cx| s.pick_sum(k, cx))).into_any_element());
        }
        let left = quarter_kit::dock::region(t).flex().flex_col().flex_none().w(px(250.)).min_h_0()
            .child(div().flex().flex_none().items_center().gap_1p5().m_2().h(px(28.)).px_2().rounded_md().bg(c(t.surface_hover)).child(icon("search", 13., c(t.ink_3))).child(div().flex_1().min_w_0().child(s.find.clone())))
            .child(div().id("sums-list").flex().flex_col().flex_1().min_h_0().overflow_y_scroll().follows_focus().pb_2().children(rows));
        let k = s.at;
        let Some(boxes) = s.boxes.get(k.id) else { return div().flex().flex_1().min_h_0().child(left) };
        let values: Vec<Option<f64>> = boxes.iter().zip(k.fields).map(|(b, f)| number(b.read(cx).text(), f)).collect();
        // A field that goes with another choice only is left out, and its number is not used.
        let asked = k.fields.iter().zip(boxes).zip(&values).filter(|((f, _), _)| f.only.is_none_or(|(at, is)| values[at] == Some(is as f64))).map(|((f, b), v)| {
            if !f.pick.is_empty() {
                return div().flex().items_start().gap_3().py_1()
                    .child(div().w(px(210.)).flex_none().pt_1().text_color(c(t.ink_2)).child(f.name))
                    .child(div().flex().flex_1().min_w_0().flex_wrap().gap_1p5().children(f.pick.iter().enumerate().map(|(i, w)| {
                        let b = b.clone();
                        quarter_kit::pieces::chip(t, SharedString::from(format!("{} {w}", f.name)), *w, *v == Some(i as f64 + 1.)).on_click(cx.listener(move |_, _, _, cx| {
                            b.update(cx, |b, cx| b.set(w, cx));
                            cx.notify();
                        }))
                    })));
            }
            div().flex().items_center().gap_3().h(px(38.))
                .child(div().w(px(210.)).flex_none().text_color(c(t.ink_2)).child(f.name))
                .child(div().flex().items_center().w(px(170.)).h(px(30.)).px_2().rounded_md().bg(c(t.surface)).font_family(t.font_mono).child(div().flex_1().min_w_0().child(b.clone())))
                .when(v.is_none(), |d| d.child(div().text_size(px(quarter_kit::scale::LABEL)).text_color(c(t.removed_ink)).child(if two_ways(b.read(cx).text()) { COMMA.into() } else { format!("Not a number in {}", if f.unit.is_empty() { "digits" } else { f.unit }) })))
        });
        let answer = match values.iter().copied().collect::<Option<Vec<f64>>>() {
            None => div(),
            Some(v) => match k.run(&v) {
                Err(e) => div().flex().items_start().gap_2().p_3().rounded_lg().bg(c(t.changed_bg)).text_color(c(t.changed_ink)).child(icon("alert", 16., c(t.changed_edge))).child(div().flex_1().child(format!("{e}."))),
                Ok(out) => div().flex().flex_col().children(out.into_iter().enumerate().map(|(i, o)| {
                    let (say, copy) = (short(o.value, o.unit), short(o.value, o.unit));
                    let words = [Some(format!("{}: {say}", o.name)), o.says()].into_iter().flatten().collect::<Vec<_>>().join(". ");
                    div().id(("sum-row", i)).role(Role::ListItem).aria_label(words).flex().items_start().gap_3().py_1p5()
                        .child(div().w(px(250.)).flex_none().pt_0p5().text_color(c(if o.main { t.ink } else { t.ink_2 })).when(o.main, |d| d.font_weight(FontWeight::MEDIUM)).child(o.name))
                        .child(div().flex_1().min_w_0()
                            .child(div().flex().items_center().gap_1().child(div().font_family(t.font_mono).text_size(px(if o.main { 18. } else { 14. })).when(o.main, |d| d.font_weight(FontWeight::SEMIBOLD).text_color(c(t.action_soft_ink))).child(say)).child(icon_button(t, ("copy-sum", i), "copy", "Copy", false, cx.listener(move |_, _, _, cx| cx.write_to_clipboard(gpui::ClipboardItem::new_string(copy.clone()))))))
                            .children(o.says().map(|n| div().text_size(px(quarter_kit::scale::LABEL)).text_color(c(if o.verdict == Some(Verdict::Fail) { t.removed_ink } else { t.ink_3 })).line_height(relative(1.4)).child(n))))
                })),
            },
        };
        let right = quarter_kit::dock::region(t).flex_1().min_w_0().min_h_0().child(div().id(SharedString::from(format!("sum {}", k.id))).size_full().overflow_y_scroll().follows_focus().child(
            div().flex().flex_col().gap_4().max_w(px(760.)).p_6()
                .child(div().child(div().text_size(px(quarter_kit::scale::HEAD)).font_weight(FontWeight::SEMIBOLD).child(k.title)).child(div().pt_1().font_family(t.font_mono).text_size(px(quarter_kit::scale::LABEL)).text_color(c(t.ink_3)).child(k.how))
                    .children(k.not_covered().map(|n| div().id("not-covered").role(Role::Note).aria_label(n).mt_2().p_3().rounded_lg().bg(c(t.changed_bg)).text_size(px(quarter_kit::scale::LABEL)).line_height(relative(1.4)).text_color(c(t.changed_ink)).child(n))))
                .child(div().children(asked))
                .child(answer),
        ));
        quarter_kit::dock::split(&t).flex_1().min_h_0().min_w_0().child(left).child(right)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Jobs 5 and 18 in the window: open the calculators, click one in the list, type into its boxes, and read what the page
    /// shows, from the tree that it offers to screen readers. By hand (see close_round2.rs): 191 kΩ for a gain of 20.
    #[gpui::test]
    fn the_page_works_a_gain_stage_out_and_warns_of_the_mains(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| quarter_kit::settings::init("Voltage", &[], cx));
        let (v, cx) = cx.add_window_view(|window, cx| Volt::new(None, window, cx));
        v.update_in(cx, |v, _, cx| v.open_sums(cx));
        let page = |cx: &mut gpui::VisualTestContext| {
            cx.simulate_accessibility_activation();
            cx.run_until_parked();
            cx.update(|w, _| w.debug_a11y_tree_json()).expect("an accessibility tree")
        };
        v.update_in(cx, |v, _, cx| {
            v.pick_sum(Calc::find("gain-stage").unwrap(), cx);
            let b = &v.sums.as_ref().unwrap().boxes["gain-stage"];
            let (gain, r) = (b[1].clone(), b[2].clone());
            gain.update(cx, |b, cx| b.set("20", cx));
            r.update(cx, |b, cx| b.set("10k", cx));
        });
        let said = page(cx);
        assert!(said.contains("Feedback resistor: 191 kΩ") && said.contains("common-mode range"), "{said}");
        v.update_in(cx, |v, _, cx| v.pick_sum(Calc::find("mains-supply").unwrap(), cx));
        let said = page(cx);
        assert!(said.contains("Bulk capacitor: 6.8 mF") && said.contains("mains voltage kills") && said.contains("inrush"), "{said}");
    }

    /// Going to the drawing for a value and back emptied every box of the calculators.
    #[gpui::test]
    fn what_was_written_is_there_after_the_calculators_are_closed(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| quarter_kit::settings::init("Voltage", &[], cx));
        let (v, cx) = cx.add_window_view(|window, cx| Volt::new(None, window, cx));
        v.update_in(cx, |v, _, cx| {
            v.open_sums(cx);
            v.pick_sum(Calc::find("gain-stage").unwrap(), cx);
            let r = v.sums.as_ref().unwrap().boxes["gain-stage"][2].clone();
            r.update(cx, |b, cx| b.set("22k", cx));
            v.open_sums(cx);
            assert!(v.sums.is_none());
            v.open_sums(cx);
            let s = v.sums.as_ref().unwrap();
            assert_eq!(s.at.id, "gain-stage");
            assert_eq!(s.boxes["gain-stage"][2].read(cx).text(), "22k");
        });
    }

    #[test]
    fn a_comma_is_never_guessed() {
        for (text, want) in [("3,3", Some(3.3)), ("0,125", Some(0.125)), ("4k7", Some(4700.)), ("10,000", None), ("1,234,567", None), ("1,234.5", None), ("1.234,5", None), ("10000", Some(1e4)), ("2,5k", Some(2500.)), ("100,00", Some(100.))] {
            assert_eq!(number(text, &voltage::calc::ALL[1].fields[0]), want, "{text}");
        }
    }

    #[test]
    fn another_unit_is_not_taken_for_the_right_one() {
        let volts = &Calc::find("divider").unwrap().fields[0];
        assert_eq!(volts.unit, "V");
        for (text, want) in [("5A", None), ("5 Hz", None), ("5 F", None), ("5 V", Some(5.)), ("500 mV", Some(0.5))] {
            assert_eq!(number(text, volts), want, "{text}");
        }
    }

    #[test]
    fn what_stands_in_a_box_at_first_is_read_back() {
        for f in ALL.iter().flat_map(|k| k.fields) {
            let v = number(&shown(f, f.at), f).unwrap_or_else(|| panic!("{}: {}", f.name, shown(f, f.at)));
            assert!((v - f.at).abs() <= f.at.abs() * 1e-3, "{}: {v} is not {}", f.name, f.at);
        }
    }
}
