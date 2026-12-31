//! The panel at the right: the part that is picked, or what to work out.

use gpui::{AnyElement, Context, Div, FontWeight, Role, SharedString, div, prelude::*, px};
use quarter_kit::FollowsFocus;
use quarter_kit::chart::si;
use quarter_kit::{Kind, button, c, icon, small_title};
use quarter_schematic::{Item, symbol};
use voltage::forms::{ANALYSES, Form, SOURCES};
use quarter_report::limits::{Answer as Held, Verdict};
use voltage::work::plain_name;

use crate::sheet::picture;
use crate::state::Volt;

impl Volt {
    fn choices(&self, all: &'static [Form], now: Form, cx: &Context<Self>) -> gpui::Stateful<Div> {
        // The kit's word track: a white pill on the grey track, as in every app.
        let words: Vec<&'static str> = all.iter().map(|f| f.title()).collect();
        let at = all.iter().position(|f| *f == now).unwrap_or(0);
        let me = cx.entity().downgrade();
        quarter_kit::pieces::text_segments(&self.theme, "analysis", &words, at, at as f32, 66., move |i, _, cx| {
            if let Some(f) = all.get(i).copied() {
                _ = me.update(cx, |s, cx| s.set_form(f, cx));
            }
        })
    }

    fn field(&self, label: &str, unit: &str, key: &str) -> Option<Div> {
        self.wide_field(label, unit, key, 94.)
    }

    /// A box with room for a longer name before it.
    fn wide_field(&self, label: &str, unit: &str, key: &str, wide: f32) -> Option<Div> {
        let t = &self.theme;
        let b = self.boxes.all.iter().find(|b| b.0 == key)?.1.clone();
        Some(
            div().flex().flex_none().items_center().gap_2().h(px(34.))
                .child(div().flex_none().w(px(wide)).text_color(c(t.ink_2)).child(label.to_string()))
                .child(div().flex().flex_1().min_w_0().items_center().h(px(28.)).px_2().rounded_md().bg(c(t.surface_hover)).font_family(t.font_mono).text_size(px(quarter_kit::scale::LABEL)).child(div().flex_1().min_w_0().child(b)).child(div().flex_none().pl_1().text_color(c(t.ink_3)).child(unit.to_string()))),
        )
    }

    /// The numbers of one part at rest: across it, through it, and the heat it makes.
    fn numbers(&self, i: usize) -> Vec<(String, String, String)> {
        let (Some(Item::Part(p)), Some(op)) = (self.desk.sheet.items.get(i), self.rest()) else { return vec![] };
        let pins = p.pins();
        let volt = |k: usize| pins.get(k).and_then(|q| self.nets.at(*q)).map(|n| if n.name == "0" { 0. } else { op.get(&format!("V({})", n.name)).and_then(|s| s.values.first().copied()).unwrap_or(f64::NAN) });
        let of = |w: &str| op.series.iter().find(|s| s.name.split_once('(').is_some_and(|(a, b)| a == w && plain_name(b.trim_end_matches(')')) == p.name())).map(|s| (s.name.clone(), s.values[0]));
        let mut out = vec![];
        if pins.len() == 2 {
            let v = volt(0).zip(volt(1)).map(|(a, b)| a - b);
            if let Some(v) = v {
                out.push(("Across it".into(), si(v, "V"), String::new()));
            }
            if let Some((name, a)) = of("I") {
                out.push(("Through it".into(), si(a, "A"), name));
                if let Some(v) = v {
                    out.push((if v * a < 0. { "Gives".into() } else { "Takes".into() }, si((v * a).abs(), "W"), String::new()));
                }
            }
        } else {
            for (w, say) in [("Ic", "Collector"), ("Ib", "Base"), ("Ie", "Emitter"), ("Id", "Drain"), ("Ig", "Gate"), ("Is", "Source")] {
                if let Some((name, a)) = of(w) {
                    out.push((say.into(), si(a, "A"), name));
                }
            }
            for (k, pin) in symbol(&p.symbol).map(|s| s.pins).unwrap_or_default().iter().enumerate() {
                if let Some(v) = volt(k) {
                    out.push((format!("At the {}", pin.name), si(v, "V"), String::new()));
                }
            }
        }
        out
    }

    pub fn side(&self, cx: &Context<Self>) -> Div {
        let t = &self.theme;
        let head = |_: &'static str, title: String, more: &'static str| div().flex().flex_none().items_center().gap_2().child(div().flex().flex_col().min_w_0().child(div().truncate().font_weight(FontWeight::SEMIBOLD).child(title)).child(div().text_size(px(quarter_kit::scale::NOTE)).text_color(c(t.ink_3)).child(more)));
        let fields = |f: Form| -> Vec<AnyElement> { f.fields().iter().filter_map(|x| Some(self.field(x.label, x.unit, x.label)?.into_any_element())).collect() };
        let mut body: Vec<AnyElement> = vec![];
        let about = self.boxes.about.and_then(|i| Some((i, self.desk.sheet.items.get(i)?)));
        match about {
            Some((i, Item::Part(p))) => {
                let sym = symbol(&p.symbol);
                body.push(
                    div().flex().flex_none().items_center().gap_3().children(sym.map(|s| div().flex_none().p_1().rounded_lg().bg(c(t.surface_sunken)).child(picture(s.name, t, 40.))))
                        .child(div().flex().flex_col().min_w_0().child(div().text_size(px(quarter_kit::scale::TITLE)).font_weight(FontWeight::SEMIBOLD).child(p.name().to_string())).child(div().truncate().text_size(px(quarter_kit::scale::LABEL)).text_color(c(t.ink_3)).child(sym.map_or_else(|| p.symbol.clone(), |s| s.title.to_string()))))
                        .into_any_element(),
                );
                body.extend(self.field("Name", "", "name").map(IntoElement::into_any_element));
                match self.boxes.form {
                    Some(f) => {
                        body.push(self.choices(&SOURCES, f, cx).into_any_element());
                        body.push(div().text_size(px(quarter_kit::scale::LABEL)).text_color(c(t.ink_3)).child(f.about()).into_any_element());
                        body.extend(fields(f));
                    }
                    None => {
                        body.extend(self.field(if sym.is_some_and(|s| s.unit.is_empty()) { "Model" } else { "Value" }, sym.map_or("", |s| s.unit), "value").map(|d| d.capture_key_down(cx.listener(|s, e, _, cx| s.value_key(e, cx))).into_any_element()));
                        body.extend(self.field("More", "", "more").map(IntoElement::into_any_element));
                        body.extend(self.field("Tolerance", "%", "tol").map(IntoElement::into_any_element));
                        let tol = self.boxes.all.iter().find(|b| b.0 == "tol").map(|b| b.1.read(cx).text().trim().to_string()).unwrap_or_default();
                        if !tol.is_empty() && voltage::spread::percent(&tol).is_none() {
                            body.push(div().text_size(px(quarter_kit::scale::LABEL)).text_color(c(t.changed_ink)).child("Not written: a tolerance is a percentage from 0 to under 100, such as 5.").into_any_element());
                        }
                        let ratings = voltage::stress::ratings_of(p);
                        if !ratings.is_empty() {
                            body.push(div().pt_2().child(small_title(t, "Ratings")).into_any_element());
                            body.extend(ratings.iter().filter_map(|r| Some(self.wide_field(r.label, r.unit, r.key, 152.)?.into_any_element())));
                            let text = |key: &str| self.boxes.all.iter().find(|b| b.0 == key).map(|b| b.1.read(cx).text().trim().to_string()).unwrap_or_default();
                            if ratings.iter().map(|r| text(r.key)).any(|x| !x.is_empty() && voltage::stress::number(&x).is_none()) {
                                body.push(div().text_size(px(quarter_kit::scale::LABEL)).text_color(c(t.changed_ink)).child("Not written: a rating is a number over 0, such as 16 or 250m.").into_any_element());
                            }
                        }
                        if sym.is_some_and(|s| !s.unit.is_empty()) && !p.value().trim_start().starts_with('{') {
                            body.push(button(t, "step-value", "Step this value", Some("chart-line"), Kind::Quiet, cx.listener(move |s, _, _, cx| s.step_part(i, cx))).debug_selector(|| "step-value".into()).into_any_element());
                        }
                    }
                }
                let n = self.numbers(i);
                if !n.is_empty() {
                    body.push(div().pt_2().child(small_title(t, "At rest")).into_any_element());
                    let fill = c(quarter_kit::tokens::colour(t, "fill"));
                    let rows: Vec<AnyElement> = n.into_iter().enumerate().map(|(k, (what, value, name))| {
                        let (a, b) = (name.clone(), name.clone());
                        let can = !name.is_empty();
                        div().id(("number", k)).flex().flex_none().items_center().gap_2().h(px(30.)).px_2().rounded(px(8.)).when(can, |d| d.hover(|h| h.bg(c(quarter_kit::tokens::colour(t, "pill")))))
                            .child(div().flex_1().text_color(c(t.ink_2)).child(what)).child(div().font_family(t.font_mono).child(value))
                            .when(can, |d| {
                                d.child(quarter_kit::icon_button(t, SharedString::from(format!("curve {name}")), "chart-line", "Show its curve", self.ink_of(&name).is_some(), cx.listener(move |s, _, _, cx| s.toggle_trace(&a, cx))))
                                    .child(quarter_kit::icon_button(t, SharedString::from(format!("lab {name}")), "list-todo", "Put it in the lab table", false, cx.listener(move |s, _, _, cx| s.lab_add(&b, cx))))
                            })
                            .into_any_element()
                    }).collect();
                    body.push(div().flex().flex_col().p(px(6.)).rounded(px(14.)).bg(fill).children(rows).into_any_element());
                }
                body.push(
                    div().flex().flex_wrap().gap_2().pt_2()
                        .child(button(t, "turn", format!("Turn   {}", quarter_kit::key_text(&self.key_of("edit.turn", cx))), Some("rotate-ccw"), Kind::Quiet, cx.listener(|s, _, w, cx| s.command("edit.turn", w, cx))))
                        .child(button(t, "flip", "Mirror", Some("columns-2"), Kind::Quiet, cx.listener(|s, _, w, cx| s.command("edit.flip", w, cx))))
                        .child(button(t, "gone", "Delete", Some("trash"), Kind::Quiet, cx.listener(|s, _, w, cx| s.command("edit.delete", w, cx))))
                        .into_any_element(),
                );
            }
            Some((_, Item::Flag(at, n))) => {
                let (name, ground) = (n.clone(), n == "0");
                body.push(head(if ground { "minus" } else { "pin" }, if ground { "Ground".into() } else { format!("Wire {n}") }, if ground { "0 V: every voltage is measured against it" } else { "Wires of one name are one wire" }).into_any_element());
                body.extend(self.field("Name", "", "flag").map(IntoElement::into_any_element));
                if !ground {
                    let curve = format!("V({})", self.nets.at(*at).map_or(name.as_str(), |n| n.name.as_str()));
                    let (a, b) = (curve.clone(), curve);
                    body.push(div().flex().gap_2().child(button(t, "wire-curve", "Show its curve", Some("chart-line"), Kind::Quiet, cx.listener(move |s, _, _, cx| s.toggle_trace(&a, cx)))).child(button(t, "wire-lab", "Lab table", Some("list-todo"), Kind::Quiet, cx.listener(move |s, _, _, cx| s.lab_add(&b, cx)))).into_any_element());
                }
            }
            Some((_, Item::Text { command, .. })) => {
                body.push(head("braces", if *command { "Command".into() } else { "Note".into() }, if *command { "For the simulator. \\n begins a new line" } else { "Words on the sheet" }).into_any_element());
                body.extend(self.field("Text", "", "text").map(IntoElement::into_any_element));
            }
            _ => {
                let f = self.boxes.form.unwrap_or(Form::Op);
                body.push(head("sliders", "What to work out".into(), if self.desk.is_deck() { "The first line of the netlist that says it" } else { "Pick a part on the sheet to change it" }).into_any_element());
                body.push(self.choices(&ANALYSES, f, cx).into_any_element());
                body.push(div().text_size(px(quarter_kit::scale::LABEL)).text_color(c(t.ink_3)).child(f.about()).into_any_element());
                body.extend(fields(f));
                let n = self.desk.picked.len();
                if n > 1 {
                    body.push(div().pt_2().text_color(c(t.ink_2)).child(format!("{n} things are picked. Drag them, turn them or copy them.")).into_any_element());
                }
                if !self.answer.meas.is_empty() {
                    body.push(div().pt_2().child(small_title(t, "Measured (.meas)")).into_any_element());
                    if !self.limits.verdicts.is_empty() {
                        body.push(div().text_size(px(quarter_kit::scale::LABEL)).font_weight(FontWeight::MEDIUM).text_color(c(if self.limits.verdicts.iter().any(|v| v.answer == Held::Crossed) { t.removed_ink } else { t.ink_2 })).child(voltage::sim_check::headline(&self.limits.verdicts, self.limits.count)).into_any_element());
                    }
                    body.push(self.meas_list());
                }
                body.push(div().pt_2().child(small_title(t, "Every wire and part")).into_any_element());
                body.push(self.trace_list(cx));
            }
        }
        quarter_kit::dock::region(t).flex().flex_col().flex_none().w(px(304.)).min_h_0().child(div().id("side").flex().flex_col().flex_1().min_h_0().overflow_y_scroll().follows_focus().p_4().gap_3().children(body))
    }

    /// What the .meas lines gave, with the step of each. One that found nothing says so, in amber. A `.meas` that has a limit
    /// says PASS, FAIL or Not checked beside its number, and those that failed stand first.
    fn meas_list(&self) -> AnyElement {
        let t = &self.theme;
        let mut rows: Vec<(&voltage::work::MeasRow, Option<&Verdict>)> = self.answer.meas.iter().take(200).map(|x| (x, voltage::sim_check::for_meas(&self.limits.verdicts, x))).collect();
        // Stable: rows keep the order of the drawing inside each group.
        rows.sort_by_key(|(_, v)| v.map_or(3, |v| voltage::sim_check::rank(&v.answer)));
        // Over the runs of a .step: the spread, the yield and a histogram, before the single runs.
        let spreads = voltage::meas_stats::over(&self.answer.meas, &self.limits.verdicts).into_iter().map(|s| {
            let line = |text: String| div().text_size(px(11.)).text_color(c(t.ink_2)).child(text);
            let tall = s.bins.iter().copied().max().unwrap_or(0).max(1) as f32;
            let judged = s.passed + s.failed + s.open;
            div().flex().flex_col().pb_2()
                .child(div().font_family(t.font_mono).text_size(px(quarter_kit::scale::LABEL)).font_weight(FontWeight::MEDIUM).child(format!("{}: {} runs", s.name, s.found)))
                .child(line(format!("Mean {}, std dev {}", si(s.mean, s.unit), si(s.sd, s.unit))))
                .child(line(format!("Min {}, max {}", si(s.min, s.unit), si(s.max, s.unit))))
                .children((judged > 0).then(|| line(format!("Yield: {} of {judged} pass ({:.1} %), {} fail, {} not checked", s.passed, 100. * s.passed as f64 / judged as f64, s.failed, s.open))))
                .children((s.missing > 0).then(|| line(format!("Not found in {} runs", s.missing))))
                .child(div().flex().items_end().gap(px(1.)).h(px(40.)).children(s.bins.iter().map(move |n| div().flex_1().h(px(40. * *n as f32 / tall)).bg(c(t.action)))))
        }).collect::<Vec<_>>();
        div().flex().flex_col().gap_1().p(px(8.)).rounded(px(14.)).bg(c(quarter_kit::tokens::colour(t, "fill"))).children(spreads).children(rows.into_iter().map(|(x, v)| {
            let value = x.m.value.map_or_else(|| "not found".to_string(), |v| si(v, x.m.unit));
            let ink = |a: &Held| match a { Held::Held => t.added_ink, Held::Crossed => t.removed_ink, Held::NotChecked(_) => t.ink_3 };
            div().flex().flex_col()
                .child(div().flex().gap_2().font_family(t.font_mono).text_size(px(quarter_kit::scale::LABEL))
                    .child(div().flex_1().min_w_0().truncate().child(x.m.name.clone()))
                    .child(div().flex_none().text_color(c(if x.m.value.is_some() { t.ink } else { t.changed_ink })).child(value))
                    .children(v.map(|v| div().flex_none().w(px(76.)).font_weight(FontWeight::MEDIUM).text_color(c(ink(&v.answer))).child(v.answer.word()))))
                .children(v.map(|v| div().text_size(px(11.)).text_color(c(t.ink_3)).child(format!("limit {}", v.range()))).filter(|_| v.is_some_and(|v| !v.range().is_empty())))
                .children(v.filter(|v| matches!(v.answer, Held::NotChecked(_)) && x.m.value.is_some()).map(|v| div().text_size(px(11.)).text_color(c(t.changed_ink)).child(v.answer.why().to_string())))
                .children(x.step.clone().map(|s| div().text_size(px(11.)).text_color(c(t.ink_3)).child(s)))
                .children(x.m.why.clone().filter(|_| x.m.value.is_none()).map(|w| div().text_size(px(11.)).text_color(c(t.changed_ink)).child(w)))
        })).into_any_element()
    }

    /// All that can be shown as a curve, with the number it has at rest.
    fn trace_list(&self, cx: &Context<Self>) -> AnyElement {
        let t = &self.theme;
        let Some(p) = self.plot().or(self.rest()) else { return div().text_color(c(t.ink_3)).child("No result yet. Complete the circuit, or click Run (F5).").into_any_element() };
        let op = self.rest();
        let (fill, pill) = (c(quarter_kit::tokens::colour(t, "fill")), c(quarter_kit::tokens::colour(t, "pill")));
        // A soft card of rows: a shown curve sits on a white row with its colour dot.
        // With .step each curve is there once for each step, "V(out) [C=10n]": the list has each name once.
        let mut seen = std::collections::HashSet::new();
        let names: Vec<String> = p.series.iter().filter(|s| !s.inner).map(|s| s.name.split(" [").next().unwrap_or(&s.name).to_string()).filter(|n| seen.insert(n.to_ascii_lowercase())).collect();
        div().flex().flex_col().p(px(6.)).rounded(px(14.)).bg(fill).children(names.into_iter().enumerate().take(400).map(move |(i, name)| {
            let on = self.ink_of(&name);
            let shown = name.split_once('(').map_or_else(|| name.clone(), |(a, b)| format!("{a}({}", plain_name(b)));
            quarter_kit::reach(t, div().id(("trace", i))).role(Role::CheckBox).aria_label(SharedString::from(shown.clone())).flex().flex_none().items_center().gap_2().h(px(30.)).px_2().rounded(px(8.)).cursor_pointer().when(on.is_some(), move |d| d.bg(pill)).when(on.is_none(), move |d| d.hover(move |h| h.bg(pill)))
                .child(div().flex_none().size(px(8.)).rounded_full().bg(c(quarter_kit::tokens::colour(t, "fill_hover"))).when_some(on, |d, ink| d.bg(c(ink))))
                .child(div().flex_1().min_w_0().truncate().font_family(t.font_mono).text_size(px(quarter_kit::scale::LABEL)).child(shown))
                .child(div().flex_none().font_family(t.font_mono).text_size(px(quarter_kit::scale::LABEL)).text_color(c(t.ink_3)).child(voltage::run_says::label(self.plot(), op.and_then(|o| o.get(&name)).map(|s| s.values[0]), &name, if name.starts_with('I') { "A" } else { "V" }, self.read_at(cx), si)))
                .on_click(cx.listener(move |s, _, _, cx| s.toggle_trace(&name, cx)))
        })).into_any_element()
    }
}
