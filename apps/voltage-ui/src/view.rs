//! The frame around the sheet: the bar, the parts, what is below, and the first page.

use gpui::{AnyElement, Context, Div, FontWeight, Render, Role, SharedString, Window, canvas, div, prelude::*, px};
use quarter_kit::FollowsFocus;
use quarter_kit::chart::{self, si};
use quarter_kit::{Kind, appear, button, c, control, icon, icon_button, key_text, small_title, busy, busy_mark};
use quarter_schematic::parts::SYMBOLS;
use voltage::lab::{number, off};
use voltage::samples::SAMPLES;
use voltage::work::plain_name;
use voltage::measure;

use crate::sheet::{paint_sheet, picture, whole};
use crate::state::{Below, Tool, Volt};

/// Under the title of the start page. Two of its buttons open captures, and the dialog for a folder shows no files on Windows.
const START: &str = "Check scope captures against limits, or draw a circuit and see what it does. Open file… takes one CSV capture, Scope captures… takes the folder that they are in.";

impl Volt {
    /// The note about a source with only a small AC signal is of the drawing, and is said over the drawing only.
    fn flat_to_say(&self) -> Option<(String, usize)> {
        self.flat_note.clone().filter(|_| self.front() == crate::state::Front::Circuit)
    }

    pub fn tip(&self, text: &str, id: &str, cx: &Context<Self>) -> String {
        match key_text(&self.key_of(id, cx)) {
            k if k.is_empty() => text.into(),
            k => format!("{text}   {k}"),
        }
    }

    /// The commands that the menus hold now: those that do something on what is in front, and a report only of a result.
    pub fn offered(&self) -> Vec<&'static str> {
        let (front, result) = (self.front(), self.has_result());
        crate::state::COMMANDS.iter().map(|c| c.0).filter(|id| crate::state::offered(id, front, result)).collect()
    }

    fn bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme.clone();
        let offered = self.offered();
        quarter_kit::menu::keep(&self.menu, &t, quarter_kit::menu::menus(crate::state::COMMANDS.iter().filter(|c| offered.contains(&c.0)).map(|(id, title, _)| (*id, *title, self.key_of(id, cx)))), cx);
        let me = cx.entity().downgrade();
        // The gear is at the foot of the rail on every screen: once.
        let (end, _) = (div(), &me);
        if self.sums.is_some() {
            return div().flex().flex_1().min_w_0().items_center().gap_1()
                .child(control(div(), cx).id("home").role(Role::Button).aria_label("Close the calculators").flex().flex_none().items_center().gap_2().h(px(32.)).px_1p5().rounded_lg().cursor_pointer().hover(|h| h.bg(c(t.surface_hover))).child(quarter_kit::brand::mark(&t)).child(div().text_size(px(quarter_kit::scale::BODY)).font_weight(FontWeight::SEMIBOLD).child("Calculators")).on_click(cx.listener(|s, _, _, cx| {
                    s.sums = None;
                    cx.notify();
                })))
                .child(self.menu.clone()).child(div().flex_1()).child(end).child(div().w(px(6.)))
                .into_any_element();
        }
        if self.captures.is_some() {
            return div().flex().flex_1().min_w_0().items_center().gap_1()
                .child(control(div(), cx).id("home").role(Role::Button).aria_label("Back to Start").flex().flex_none().items_center().gap_2().h(px(32.)).px_1p5().rounded_lg().cursor_pointer().hover(|h| h.bg(c(t.surface_hover))).child(quarter_kit::brand::mark(&t)).child(div().font_weight(FontWeight::SEMIBOLD).child(self.captures.as_ref().map(crate::captures::Captures::name).unwrap_or_default())).on_click(cx.listener(|s, _, _, cx| s.leave_captures(cx))))
                .child(self.menu.clone()).child(div().flex_1())
                .child(control(icon_button(&t, "file.captures", "folder-open", "Open a different folder", false, cx.listener(|s, _, _, cx| s.ask_captures(cx))), cx))
                .child(end).child(div().w(px(6.)))
                .into_any_element();
        }
        if self.paper.is_some() {
            return self.paper_bar(end, cx);
        }
        if self.home {
            // The gear is at the foot of the rail on Start: once per screen.
            return div().flex().flex_1().items_center().pr(px(6.)).child(quarter_kit::titlebar::lead(&t, "voltage", "Voltage", self.menu.clone())).child(div().flex_1()).into_any_element();
        }
        if let Some(d) = &self.bench {
            return div().flex().flex_1().min_w_0().items_center().gap_1()
                .child(control(div(), cx).id("home").role(Role::Button).aria_label("Back to Start").flex().flex_none().items_center().gap_2().h(px(32.)).px_1p5().rounded_lg().cursor_pointer().hover(|h| h.bg(c(t.surface_hover))).child(quarter_kit::brand::mark(&t)).child(div().text_size(px(quarter_kit::scale::BODY)).font_weight(FontWeight::SEMIBOLD).child(d.title.clone())).when(self.layout_dirty(), |x| x.child(div().size(px(7.)).rounded_full().bg(c(t.action)))).on_click(cx.listener(|s, _, w, cx| {
                    let page = s.start.page;
                    s.to_start(page, w, cx);
                })))
                .child(self.menu.clone())
                .child(div().flex_1())
                .when(d.edit.is_some(), |x| x.child(control(icon_button(&t, "file.save", "save", self.tip("Save", "file.save", cx), false, cx.listener(|s, _, w, cx| s.command("file.save", w, cx))), cx)))
                .child(control(icon_button(&t, "file.open", "folder-open", self.tip("Open", "file.open", cx), false, cx.listener(|s, _, _, cx| s.ask_open(cx))), cx))
                .child(end)
                .child(div().w(px(6.)))
                .into_any_element();
        }
        if let Some(k) = &self.chip {
            return div().flex().flex_1().min_w_0().items_center().gap_1()
                .child(control(div(), cx).id("home").role(Role::Button).aria_label("Back to Start").flex().flex_none().items_center().gap_2().h(px(32.)).px_1p5().rounded_lg().cursor_pointer().hover(|h| h.bg(c(t.surface_hover))).child(quarter_kit::brand::mark(&t)).child(div().text_size(px(quarter_kit::scale::BODY)).font_weight(FontWeight::SEMIBOLD).child(k.title.clone())).on_click(cx.listener(|s, _, _, cx| {
                    if s.save_chip(cx) {
                        s.stop_chip(cx);
                        (s.home, s.chip) = (true, None);
                    }
                    cx.notify();
                })))
                .child(self.menu.clone())
                .child(div().flex_1())
                .child(control(icon_button(&t, "file.open", "folder-open", self.tip("Open", "file.open", cx), false, cx.listener(|s, _, _, cx| s.ask_open(cx))), cx))
                .child(end)
                .child(div().w(px(6.)))
                .into_any_element();
        }
        div().flex().flex_1().min_w_0().items_center().gap_1()
            .child(control(div(), cx).id("home").role(Role::Button).aria_label("Back to Start").flex().flex_none().items_center().gap_2().h(px(32.)).px_1p5().rounded_lg().cursor_pointer().hover(|h| h.bg(c(t.surface_hover))).child(quarter_kit::brand::mark(&t)).child(div().text_size(px(quarter_kit::scale::BODY)).font_weight(FontWeight::SEMIBOLD).child(self.title.clone())).when(self.desk.is_dirty(), |d| d.child(div().size(px(7.)).rounded_full().bg(c(t.action)))).on_click(cx.listener(|s, _, w, cx| {
                let page = s.start.page;
                s.to_start(page, w, cx);
            })))
            .child(self.menu.clone())
            // The tools float over the sheet (tool_pill); Open and Save are in the File menu and on their keys.
            .child(div().flex_1())
            .child(div().text_size(px(quarter_kit::scale::LABEL)).text_color(c(t.ink_3)).map(|d| if self.slow { d.child(busy(&t, "voltage", self.ticket as usize, cx)) } else if let Some(said) = self.run_said.clone() { d.text_color(c(t.ink)).child(said) } else { d.child(self.state()) }))
            // Pressed before there is a result, it says what to do first.
            .child(control(button(&t, "save-report", "Save report…", None, Kind::Quiet, cx.listener(|s, _, w, cx| s.command("file.report", w, cx))), cx).debug_selector(|| "save-report".into()))
            .child(control(button(&t, "run", if self.working || self.pressed.is_some_and(|p| p.elapsed() < std::time::Duration::from_millis(350)) { "Running…" } else { "Run" }, Some("play"), Kind::Primary, cx.listener(|s, _, w, cx| s.command("run", w, cx))), cx))
            .child(end)
            .child(div().w(px(6.)))
            .into_any_element()
    }

    /// The tools of the sheet, in the kit's floating pill at the bottom of it.
    fn tools(&self, cx: &Context<Self>) -> Div {
        let t = &self.theme;
        let tool = |id: &'static str, name: &'static str, text: &str, on: bool| quarter_kit::pieces::tool(t, id, name, self.tip(text, id, cx), on, cx.listener(move |s, _, w, cx| s.command(id, w, cx))).into_any_element();
        quarter_kit::pieces::tool_pill(t, vec![
            vec![tool("edit.undo", "undo-2", "Undo", false), tool("edit.redo", "redo-2", "Redo", false)],
            vec![tool("tool.wire", "wire", "Draw wire", matches!(self.tool, Tool::Wire(_))), tool("tool.ground", "ground", "Place ground", self.tool == Tool::Ground), tool("tool.name", "pin", "Place net label", self.tool == Tool::Name)],
            vec![tool("view.fit", "maximize", "Zoom to fit", false)],
        ])
    }

    fn state(&self) -> String {
        match (self.answer.faults.len(), self.plot()) {
            (0, Some(p)) => format!("{}, {} points", p.title, p.x.len()),
            (0, None) if self.rest().is_some() => "At rest".into(),
            (0, None) => String::new(),
            (1, _) => "1 problem".into(),
            (n, _) => format!("{n} problems"),
        }
    }

    fn parts(&self, cx: &Context<Self>) -> Div {
        let t = &self.theme;
        let mut rows: Vec<AnyElement> = vec![];
        let mut group = "";
        for s in SYMBOLS.iter().filter(|s| !matches!(s.name, "e2" | "nmos4" | "pmos4")) {
            if s.group != group {
                group = s.group;
                rows.push(div().px_2().pt_2().pb_0p5().child(small_title(t, group)).into_any_element());
            }
            let on = self.tool == Tool::Put(s.name);
            let name = s.name;
            rows.push(
                quarter_kit::reach(t, div().id(name)).role(Role::Button).aria_label(s.title).flex().flex_none().items_center().gap_2().h(px(38.)).px_1p5().mx_1().rounded_lg().cursor_pointer().when(on, |d| d.bg(c(t.surface_selected))).when(!on, |d| d.hover(|h| h.bg(c(t.surface_hover))))
                    .child(picture(name, t, 34.))
                    .child(div().flex_1().min_w_0().truncate().text_size(px(quarter_kit::scale::LABEL)).child(s.title))
                    .on_click(cx.listener(move |s, _, w, cx| {
                        w.focus(&s.focus, cx);
                        s.take(name, cx);
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }
        quarter_kit::dock::region(t).flex().flex_col().flex_none().w(px(206.)).min_h_0().child(div().id("parts").flex().flex_col().flex_1().min_h_0().overflow_y_scroll().follows_focus().pb_2().children(rows))
    }

    fn below(&self, cx: &mut Context<Self>) -> Div {
        let t = self.theme.clone();
        let wrong = self.answer.faults.len() + self.answer.doubts.len();
        let tab = |b: Below, label: String| {
            // The kit's tab: a grey pill when it is open, never blue.
            // A window test finds the tab by its first word or two; the number beside Problems and Limits is left out.
            let name = format!("tab {}", label.split("  ").next().unwrap_or_default());
            quarter_kit::tabs::tab(&t, SharedString::from(label.clone()), SharedString::from(label.clone()), self.below == b).debug_selector(move || name).child(label).on_click(cx.listener(move |s, _, _, cx| {
                s.show_below(b, cx);
            }))
        };
        let head = div().flex().flex_none().flex_wrap().items_center().gap_1().min_h(px(36.)).px_2().py_0p5()
            .child(tab(Below::Curves, "Curves".into())).child(tab(Below::Steps, "Steps".into())).child(tab(Below::Lab, "Lab table".into())).child(tab(Below::Problems, if wrong > 0 { format!("Problems  {wrong}") } else if self.answer.models.is_empty() { "Problems".into() } else { "Models used".into() })).child(tab(Below::Limits, match self.limits.verdicts.iter().filter(|v| v.answer == quarter_report::limits::Answer::Crossed).count() { 0 => match self.spread.result.as_ref().map_or(0, voltage::spread::Worst::failed) { 0 if self.limits.capture.as_ref().and_then(|k| k.band.as_ref()).is_some_and(|b| b.exit() == 3) => "Limits  capture outside".into(), 0 => "Limits".into(), n => format!("Limits  {n} failed in the worst case") }, n => format!("Limits  {n} failed") })).child(tab(Below::Ratings, match self.ratings.table.as_ref().map_or(0, voltage::stress::Table::failed) { 0 => "Ratings".into(), n => format!("Ratings  {n} over") })).child(tab(Below::Netlist, "Netlist".into())).child(tab(Below::Ask, "Ask".into()))
            .child(div().flex_1())
            .when(self.below == Below::Limits, |d| d.child(self.spread_track(cx)))
            .when(self.below == Below::Steps && !self.steps.is_empty(), |d| d.child(icon_button(&t, "copy-steps", "copy", "Copy the steps", false, cx.listener(|s, _, _, cx| {
                // The steps on show are of the drawing before the change.
                if s.working {
                    return s.say("The circuit is being worked out. Copy the steps when it is done.", false, cx);
                }
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(voltage::steps::text(&s.steps)));
                s.say("The steps are copied.", true, cx);
            }))))
            .when(self.below == Below::Curves, |d| {
                d.children(self.traces.iter().filter(|x| x.on).filter_map(|x| Some((x.name.clone(), self.ink_of(&x.name)?))).map(|(name, ink)| {
                    let shown = name.split_once('(').map_or_else(|| name.clone(), |(a, b)| format!("{a}({}", plain_name(b)));
                    quarter_kit::reach(&t, div().id(SharedString::from(format!("shown {name}")))).role(Role::Button).aria_label(SharedString::from(format!("Hide {shown}"))).flex().flex_none().items_center().gap_1p5().h(px(22.)).px_2().rounded_full().cursor_pointer().bg(c(ink).opacity(0.12)).text_size(px(quarter_kit::scale::NOTE)).font_family(t.font_mono).child(div().size(px(7.)).rounded_full().bg(c(ink))).child(shown).child(icon("x", 11., c(t.ink_3))).on_click(cx.listener(move |s, _, _, cx| s.toggle_trace(&name, cx)))
                }))
                .children(self.cases_head(cx))
                .when(self.plot().is_some_and(|p| p.axis_unit == "s"), |d| d.child(button(&t, "spectrum", if self.spectrum.is_some() { "Back to time" } else { "Spectrum" }, None, Kind::Quiet, cx.listener(|s, _, _, cx| s.toggle_spectrum(cx))).debug_selector(|| "spectrum".into())))
                .when(!self.measured.is_empty(), |d| d.child(button(&t, "measured-x", "Remove measured", Some("x"), Kind::Quiet, cx.listener(|s, _, _, cx| s.drop_measured(cx))).debug_selector(|| "measured-x".into())))
                .child(icon_button(&t, "add-measured", "folder-open", "Lay a scope's CSV file over it", false, cx.listener(|s, _, _, cx| s.ask_open(cx))))
                .child(icon_button(&t, "export", "external-link", "Write the curves as CSV", false, cx.listener(|s, _, _, cx| s.export(cx))))
            });
        let body: AnyElement = match self.below {
            Below::Curves if self.plot().is_some() => div().flex().flex_1().min_h_0().child(div().flex().flex_col().flex_1().min_w_0().min_h_0().child(self.tune_strip(cx)).child(div().flex_1().min_w_0().min_h_0().p_1p5().child(self.chart.clone()))).child(self.numbers_list(cx)).into_any_element(),
            Below::Curves => self.rest_list(cx),
            Below::Steps => self.steps_page(cx),
            Below::Ask => self.ask_page(cx),
            Below::Lab => self.lab_table(cx),
            Below::Netlist if self.answer.netlist.is_empty() => div().flex().flex_1().items_center().justify_center().p_6().text_color(c(t.ink_2)).child(div().max_w(px(560.)).text_center().child(self.empty_says())).into_any_element(),
            Below::Netlist => div().id("netlist").flex_1().min_h_0().overflow_y_scroll().p_3().font_family(t.font_mono).text_size(px(quarter_kit::scale::LABEL)).text_color(c(t.ink_2)).children(self.answer.netlist.lines().map(|l| div().min_h(px(17.)).child(l.to_string()))).into_any_element(),
            Below::Problems => self.problems(cx),
            Below::Limits if self.spread.on => self.worst_page(cx),
            Below::Limits => self.limits_page(cx),
            Below::Ratings => self.ratings_page(cx),
        };
        quarter_kit::dock::region(&t).debug_selector(|| "below".into()).flex().flex_col().flex_none().h(px(290.)).w_full().min_w_0().min_h_0().overflow_hidden().child(head).child(body)
    }

    /// The way to the answer, as on paper. What is picked on the sheet stands first.
    fn steps_page(&self, cx: &Context<Self>) -> AnyElement {
        let t = &self.theme;
        if self.steps.is_empty() {
            let say = self.empty_says();
            return div().flex().flex_1().items_center().justify_center().p_6().text_color(c(t.ink_2)).child(div().max_w(px(560.)).text_center().child(say)).into_any_element();
        }
        let picked = if self.desk.picked.len() == 1 { self.desk.picked.first().copied() } else { None };
        let sees = self.steps.first().is_some_and(|b| b.title.starts_with("What "));
        div().id("steps").flex().flex_col().flex_1().w_full().min_w_0().min_h_0().overflow_y_scroll().follows_focus().p_3().gap_2()
            .when(!sees, |d| d.child(div().flex_none().text_size(px(quarter_kit::scale::LABEL)).text_color(c(t.ink_3)).child("The circuit at rest. Pick a resistor, a capacitor or a coil on the sheet to see what it sees of the rest: Thévenin, and its time constant.")))
            .children(self.steps.iter().enumerate().map(|(i, b)| {
                let part = b.part;
                let on = part.is_some() && part == picked;
                quarter_kit::reach(t, div().id(("step", i))).role(Role::ListItem).aria_label(SharedString::from(b.title.clone())).flex().flex_col().flex_none().w_full().min_w_0().px_3().py_2().rounded_lg().when(on, |d| d.bg(c(t.action_soft)))
                    .when(part.is_some() && !on, |d| d.cursor_pointer().hover(|h| h.bg(c(t.surface_hover))))
                    .child(div().pb_1().font_weight(FontWeight::SEMIBOLD).child(b.title.clone()))
                    .children(b.lines.iter().map(|l| div().w_full().min_h(px(19.)).font_family(t.font_mono).text_size(px(quarter_kit::scale::LABEL)).text_color(c(t.ink_2)).child(l.clone())))
                    .on_click(cx.listener(move |s, _, _, cx| {
                        if let Some(p) = part {
                            s.desk.picked = [p].into();
                            s.picked(cx);
                        }
                    }))
            }))
            .into_any_element()
    }

    /// A question for the person's own agent program. It gets words and gives words.
    fn ask_page(&self, cx: &Context<Self>) -> AnyElement {
        let t = &self.theme;
        let a = &self.asking;
        let Some(f) = a.found.get(a.which) else {
            let say = if a.looked { "There is no agent on this computer that Voltage can ask. With Claude Code or Codex installed and signed in, you can ask about this circuit here. Voltage needs no key of its own." } else { "Looking for your agent…" };
            return div().flex().flex_1().items_center().justify_center().p_6().text_color(c(t.ink_2)).child(div().max_w(px(560.)).text_center().child(say)).into_any_element();
        };
        let name = f.agent.name;
        let idea = |id: &'static str, text: &'static str| button(t, id, text, None, Kind::Quiet, cx.listener(move |s, _, w, cx| {
            let q = s.asking.question.clone();
            q.update(cx, |q, cx| {
                q.set(text, cx);
                q.to_end(cx);
            });
            w.focus(&q.read(cx).focus.clone(), cx);
        }));
        let lines = |text: &str| text.lines().map(|l| div().w_full().min_h(px(19.)).child(l.to_string())).collect::<Vec<_>>();
        let quiet = |text: String| div().w_full().text_size(px(quarter_kit::scale::LABEL)).text_color(c(t.ink_3)).child(text);
        let body: AnyElement = if a.text {
            let text = self.ask_text(cx).unwrap_or_else(|e| e);
            div().flex().flex_col().w_full().min_w_0().font_family(t.font_mono).text_size(px(quarter_kit::scale::LABEL)).text_color(c(t.ink_2)).children(lines(&text)).into_any_element()
        } else if a.busy {
            div().flex().items_center().gap_2().child(busy_mark("voltage", 15., c(t.action), cx)).child(format!("{name} reads the circuit…")).into_any_element()
        } else {
            match &a.answer {
                Some((q, Ok(text), about, who)) => div().flex().flex_col().w_full().min_w_0().gap_2()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(q.clone()))
                    .when(*about != self.answer.netlist, |d| d.child(div().text_size(px(quarter_kit::scale::LABEL)).text_color(c(t.changed_ink)).child("The circuit has changed since this answer.")))
                    .child(div().flex().flex_col().w_full().min_w_0().children(lines(text)))
                    .child(quiet(format!("From {who}. An agent can be wrong: the numbers on the sheet and under Steps are the simulator's.")))
                    .into_any_element(),
                Some((_, Err(why), _, _)) => div().w_full().text_color(c(t.removed_ink)).child(why.clone()).into_any_element(),
                None => div().flex().flex_col().w_full().min_w_0().gap_2()
                    .child(div().flex().flex_wrap().gap_2().child(idea("idea-steps", "Walk me through this circuit step by step")).child(idea("idea-hand", "How do I find these numbers by hand?")).child(idea("idea-wrong", "Is anything wrong with this circuit?")))
                    .child(quiet(format!("{name} gets this circuit as text, with its values and results, and your question. {} You pay for it through your own plan with its maker.", f.agent.held)))
                    .into_any_element(),
            }
        };
        let many = a.found.len() > 1;
        div().flex().flex_col().flex_1().w_full().min_w_0().min_h_0()
            .child(
                div().flex().flex_none().w_full().items_center().gap_2().px_3().pt_3().pb_2()
                    .child(div().flex().flex_1().min_w_0().items_center().h(px(30.)).px_2().rounded_md().bg(c(t.surface_hover)).child(div().flex_1().min_w_0().child(a.question.clone())))
                    .child(if a.busy {
                        button(t, "ask-stop", "Stop", Some("square"), Kind::Quiet, cx.listener(|s, _, _, cx| {
                            s.stop_asking();
                            cx.notify();
                        }))
                    } else {
                        button(t, "ask-go", format!("Ask {name}"), Some("message-square"), Kind::Primary, cx.listener(|s, _, _, cx| s.ask(cx)))
                    })
                    .when(many && !a.busy, |d| d.child(icon_button(t, "ask-other", "refresh-cw", "Ask another agent of yours", false, cx.listener(|s, _, _, cx| {
                        s.asking.which = (s.asking.which + 1) % s.asking.found.len().max(1);
                        cx.notify();
                    }))))
                    .child(icon_button(t, "ask-text", "eye", "Show all that the agent gets", a.text, cx.listener(|s, _, _, cx| {
                        s.asking.text = !s.asking.text;
                        cx.notify();
                    }))),
            )
            .child(div().id("ask-said").flex_1().w_full().min_w_0().min_h_0().overflow_y_scroll().follows_focus().px_3().pb_3().child(body))
            .into_any_element()
    }

    /// Why a panel has nothing to show yet, and what to do about it.
    pub fn empty_says(&self) -> String {
        match self.answer.faults.first() {
            Some(f) => f.text.clone(),
            None if self.working => "Calculating…".into(),
            None if self.desk.is_deck() && self.answer.plots.is_empty() => "There is no result for this netlist yet. Click Run (F5).".into(),
            None if !self.desk.is_deck() && self.desk.sheet.parts().next().is_none() => "The sheet is empty. Click Voltage source in the list on the left, then click the sheet. Place a resistor the same way. Connect them with Draw wire and add Place ground, in the tools on the sheet. The result appears here.".into(),
            None if self.answer.plots.is_empty() => "There is no result for this drawing yet. Click Run (F5).".into(),
            None => "This run has nothing to show here. Look in the other tabs.".into(),
        }
    }

    /// With only a point of rest there is no curve: the numbers are the answer.
    fn rest_list(&self, cx: &Context<Self>) -> AnyElement {
        let t = &self.theme;
        let Some(op) = self.rest() else {
            let say = self.empty_says();
            return div().flex().flex_1().items_center().justify_center().p_6().text_color(c(t.ink_2)).child(div().max_w(px(560.)).text_center().child(say)).into_any_element();
        };
        div().id("rest").flex_1().min_h_0().overflow_y_scroll().follows_focus().p_3().child(div().flex().flex_wrap().gap_2().children(op.series.iter().filter(|s| !s.inner).take(200).map(|s| {
            let name = s.name.split_once('(').map_or_else(|| s.name.clone(), |(a, b)| format!("{a}({}", plain_name(b)));
            let raw = s.name.clone();
            quarter_kit::reach(t, div().id(SharedString::from(format!("rest {name}")))).role(Role::Button).aria_label(SharedString::from(format!("Put {name} in the lab table"))).flex().flex_col().min_w(px(116.)).px_3().py_1p5().rounded_lg().cursor_pointer().hover(|h| h.bg(c(t.surface_hover)))
                .child(div().text_size(px(quarter_kit::scale::NOTE)).text_color(c(t.ink_3)).font_family(t.font_mono).child(name)).child(div().text_size(px(quarter_kit::scale::TITLE)).font_weight(FontWeight::SEMIBOLD).child(si(s.values[0], s.unit)))
                .on_click(cx.listener(move |s, _, _, cx| s.lab_add(&raw, cx)))
        }))).into_any_element()
    }

    /// What a scope would show beside the curves, for what is in sight.
    fn numbers_list(&self, cx: &Context<Self>) -> AnyElement {
        let t = &self.theme;
        let ch = self.chart.read(cx);
        let (from, to) = ch.range();
        let row = |a: &str, b: String| div().flex().justify_between().gap_2().child(div().text_color(c(t.ink_3)).child(a.to_string())).child(div().font_family(t.font_mono).child(b));
        let time = ch.axis.as_ref() == "Time";
        if self.spectrum.is_some() && ch.axis.as_ref() == "Frequency" {
            let blocks = self.spectra.iter().take(6).map(|(name, unit, got)| {
                let head = div().font_weight(FontWeight::MEDIUM).child(name.clone());
                let d = div().flex().flex_col().pb_2().child(head);
                match got {
                    Ok(s) => d.children(s.rows(unit).into_iter().map(|(a, b)| row(&a, b))),
                    Err(why) => d.child(div().text_color(c(t.ink_3)).child(format!("No spectrum: {why}."))),
                }
            });
            return div().id("numbers").flex().flex_col().flex_none().w(px(204.)).min_h_0().overflow_y_scroll().follows_focus().p_3().text_size(px(quarter_kit::scale::LABEL)).children(blocks).into_any_element();
        }
        // What the kept run had stands under the number of this one, and the kept curves have no numbers of their own.
        let was = |v: Option<String>| v.map(|v| div().flex().justify_end().text_size(px(quarter_kit::scale::NOTE)).text_color(c(t.ink_3)).child(format!("before {v}")));
        let blocks: Vec<AnyElement> = ch.curves.iter().filter(|x| x.unit != "°" && !crate::tune::is_before(x)).take(6).map(|x| {
            let old = crate::tune::before_of(&ch.curves, x);
            let old_n = old.map_or(0, |o| if o.run > 0 { o.run } else { o.x.len() });
            let mut d = div().flex().flex_col().pb_2().child(div().flex().items_center().gap_1p5().font_weight(FontWeight::MEDIUM).child(div().size(px(8.)).rounded_full().bg(x.ink)).child(x.name.clone()));
            let n = if x.run > 0 { x.run } else { x.x.len() };
            if x.unit == "dB" {
                let top = x.y.iter().copied().fold(f64::NEG_INFINITY, f64::max);
                let shown = |top: f64| if top.is_finite() { format!("{:.2} dB", if top.abs() < 0.005 { 0. } else { top }) } else { "–".to_string() };
                d = d.child(row("Max", shown(top))).children(was(old.map(|o| shown(o.y.iter().copied().fold(f64::NEG_INFINITY, f64::max)))));
                for (what, f) in measure::corner_words(&x.x[..n], &x.y[..n]).into_iter().take(3) {
                    d = d.child(row(what, si(f, "Hz")));
                }
                let phase = format!("{} phase", x.name);
                if let Some(m) = ch.curves.iter().find(|p| p.unit == "°" && p.name.as_ref() == phase).and_then(|p| measure::margins(&x.x[..n], &x.y[..n], &p.y)) {
                    d = d.child(div().pt_1().text_color(c(t.ink_3)).child("If this is a loop gain"))
                        .child(row("Crossover", si(m.crossover, "Hz")))
                        .child(row("Phase margin", format!("{:.1}°", m.phase_margin)))
                        .child(row("Gain margin", m.gain_margin.map_or_else(|| "no −180° here".to_string(), |(db, f)| format!("{db:.1} dB at {}", si(f, "Hz")))));
                }
            } else if n < x.x.len() {
                // A sweep of two sources: the numbers are over all its curves, and say so.
                if let Some((min, max, all)) = measure::over_runs(&x.x, &x.y, n, from, to) {
                    let m = old.and_then(|o| measure::over_runs(&o.x, &o.y, old_n, from, to));
                    d = d.child(div().text_color(c(t.ink_3)).child(format!("Over all {all} curves")))
                        .child(row("Max", si(max, x.unit))).children(was(m.map(|m| si(m.1, x.unit)))).child(row("Min", si(min, x.unit))).children(was(m.map(|m| si(m.0, x.unit)))).child(row("Peak to peak", si(max - min, x.unit))).children(was(m.map(|m| si(m.1 - m.0, x.unit))));
                }
            } else if let Some(m) = measure::measure(&x.x[..n], &x.y[..n], from, to) {
                let o = old.and_then(|o| measure::measure(&o.x[..old_n], &o.y[..old_n], from, to));
                let of = |f: fn(&measure::Measured) -> f64| was(o.as_ref().map(|o| si(f(o), x.unit)));
                d = d.child(row("Max", si(m.max, x.unit))).children(of(|m| m.max)).child(row("Min", si(m.min, x.unit))).children(of(|m| m.min)).child(row("Peak to peak", si(m.peak_to_peak, x.unit))).children(of(|m| m.peak_to_peak));
                if time {
                    // What the rise time is measured between, when the curve stays somewhere.
                    d = d.children(m.settled.1.map(|v| row("High level", si(voltage::measure::shown_level(v, m.min, m.max), x.unit)))).children(m.settled.0.map(|v| row("Low level", si(voltage::measure::shown_level(v, m.min, m.max), x.unit))));
                    d = d.child(row("Mean", si(m.mean, x.unit))).children(of(|m| m.mean)).child(row("RMS", si(m.rms, x.unit))).children(of(|m| m.rms));
                    // Which part of the curve these two are of, for .meas AVG over the same span is of all of it.
                    d = d.children(m.window("s").map(|w| div().text_color(c(t.ink_3)).child(format!("Mean and RMS {w}"))));
                    d = d.children(m.frequency.map(|f| row("Frequency", si(f, "Hz")))).children(m.frequency.map(|f| row("Period", si(1. / f, "s")))).children(m.duty.map(|v| row("Duty", format!("{:.1} %", v * 100.)))).children(m.rise.map(|v| row("Rise, 10–90 %", voltage::bench::rise_under(&m).filter(|_| x.dashed).map_or_else(|| si(v, "s"), |most| format!("under {}", si(most, "s"))))));
                }
            } else if x.y[..n].iter().any(|v| !v.is_finite()) {
                // V(out)/V(in) while V(in) is 0. No number is made of the points that are left.
                d = d.child(div().text_color(c(t.ink_3)).child("At some points this is no number, such as a division by 0, so it has no Max, Mean or RMS."));
            }
            for (k, at) in ch.cursors.iter().enumerate() {
                d = d.children(voltage::run_says::span_of(&chart::at_runs(x, *at), x.unit, si).map(|v| row(["At A", "At B"][k.min(1)], v)));
                d = d.children(was(old.and_then(|o| voltage::run_says::span_of(&chart::at_runs(o, *at), x.unit, si))));
            }
            if let [a, b] = ch.cursors[..] {
                // Each curve against itself.
                let by: Vec<f64> = chart::at_runs(x, a).iter().zip(chart::at_runs(x, b)).map(|(p, q)| q - p).collect();
                d = d.children(voltage::run_says::span_of(&by, x.unit, si).map(|v| row("B − A", v)));
            }
            d.into_any_element()
        }).collect();
        // Of many runs only the first have their numbers here, and that is said.
        let many = ch.curves.iter().filter(|x| x.unit != "°" && !crate::tune::is_before(x)).count();
        let apart = if let [a, b] = ch.cursors[..] { Some(row("B − A", si(b - a, ch.axis_unit)).when(time && a != b, |d| d.child(format!("{}", si(1. / (b - a).abs(), "Hz"))))) } else { None };
        div().id("numbers").flex().flex_col().flex_none().w(px(204.)).min_h_0().overflow_y_scroll().follows_focus().p_3().text_size(px(quarter_kit::scale::LABEL))
            .children(apart.map(|d| d.pb_2()))
            .children(blocks)
            .when(many > 6, |d| d.child(div().pb_2().text_color(c(t.ink_3)).child(format!("Numbers of the first 6 of {many} curves. Those of every run are in the workbook, and a .meas has its spread at the right."))))
            .when(ch.cursors.is_empty(), |d| d.child(div().text_color(c(t.ink_3)).child("Press on the curves to set a cursor. With Shift, a second one.")))
            .into_any_element()
    }

    fn lab_table(&self, cx: &Context<Self>) -> AnyElement {
        let t = &self.theme;
        let op = self.rest();
        let percent = |v: Option<f64>| match v {
            None => div().text_color(c(t.ink_3)).child("–"),
            Some(v) => div().text_color(c(if v.abs() <= 1. { t.added_ink } else if v.abs() <= 5. { t.changed_ink } else { t.removed_ink })).child(format!("{v:+.1} %")),
        };
        // The kit's table: a grey head with round ends, every second row on a faint fill, no lines.
        let rows = self.lab.rows.iter().zip(&self.lab_boxes).enumerate().map(|(i, (r, b))| {
            let s = op.and_then(|o| o.get(&r.what));
            let (sim, unit) = (s.map(|s| s.values[0]), s.map_or("", |s| s.unit));
            let (hand, meter) = (number(&r.hand), number(&r.measured));
            let name = r.what.split_once('(').map_or_else(|| r.what.clone(), |(a, b)| format!("{a}({}", plain_name(b)));
            let edit = |b: &gpui::Entity<quarter_kit::input::Input>| quarter_kit::pieces::field(t, div().font_family(t.font_mono).text_size(px(quarter_kit::scale::LABEL)).child(b.clone()), "", false).into_any_element();
            quarter_kit::pieces::table_row(t, i, [
                (130., div().font_family(t.font_mono).child(name).into_any_element()),
                (130., edit(&b[0])),
                (120., div().font_family(t.font_mono).child(sim.map_or_else(|| "–".into(), |v| si(v, unit))).into_any_element()),
                (130., edit(&b[1])),
                (110., percent(off(hand, sim)).into_any_element()),
                (110., percent(off(meter, sim)).into_any_element()),
                (110., percent(off(meter, hand)).into_any_element()),
                (40., icon_button(t, ("lab-gone", i), "x", "Take this line away", false, cx.listener(move |s, _, _, cx| s.lab_remove(i, cx))).into_any_element()),
            ]).h(px(40.))
        });
        let head = quarter_kit::pieces::table_head(t, ["Quantity", "By hand", "Simulated", "Measured", "Hand − sim", "Meter − sim", "Meter − hand", ""].into_iter().zip([130., 130., 120., 130., 110., 110., 110., 40.]).map(|(n, w)| (w, div().child(n).into_any_element())));
        let more: Vec<String> = op.into_iter().flat_map(|o| &o.series).filter(|s| !s.inner).map(|s| s.name.clone()).filter(|n| !self.lab.rows.iter().any(|r| r.what == *n)).take(14).collect();
        div().id("lab").flex().flex_col().flex_1().min_w_0().min_h_0().overflow_scroll().p_2()
            .when(self.lab.rows.is_empty(), |d| d.child(div().p_2().text_color(c(t.ink_2)).child("Compare what you worked out by hand, what Voltage says and what your meter shows. Pick what to compare:")))
            .when(!self.lab.rows.is_empty(), |d| d.child(head).children(rows))
            .children(self.lab.torn.iter().map(|(what, why)| div().px_2().py_1().text_size(px(quarter_kit::scale::LABEL)).text_color(c(t.changed_ink)).child(format!("{what} is not compared. {why} Correct the file beside the drawing and open the drawing again."))))
            .child(div().flex().flex_wrap().gap_1().p_2().children(more.into_iter().map(|n| {
                let shown = n.split_once('(').map_or_else(|| n.clone(), |(a, b)| format!("{a}({}", plain_name(b)));
                button(t, SharedString::from(format!("add {n}")), shown, Some("plus"), Kind::Quiet, cx.listener(move |s, _, _, cx| s.lab_add(&n, cx)))
            })))
            .when(op.is_none(), |d| d.child(div().px_2().text_color(c(t.ink_3)).child(self.empty_says())))
            .when(self.file.is_none() && !self.lab.rows.is_empty(), |d| d.child(div().px_2().text_size(px(quarter_kit::scale::LABEL)).text_color(c(t.ink_3)).child("Save the drawing and this table is kept beside it.")))
            .into_any_element()
    }

    fn problems(&self, cx: &Context<Self>) -> AnyElement {
        let t = &self.theme;
        let row = |i: usize, name: &'static str, ink: &'static str, x: &voltage::work::Said| {
            let part = x.part;
            quarter_kit::reach(t, div().id(("said", i))).role(Role::ListItem).aria_label(SharedString::from(x.text.clone())).flex().flex_none().items_start().gap_2().p_2().rounded_lg().when(part.is_some(), |d| d.cursor_pointer().hover(|h| h.bg(c(t.surface_hover)))).child(div().pt_0p5().child(icon(name, 15., c(ink)))).child(div().flex_1().child(x.text.clone())).on_click(cx.listener(move |s, _, _, cx| {
                if let Some(p) = part {
                    s.desk.picked = [p].into();
                    s.picked(cx);
                }
            }))
        };
        if self.answer.faults.is_empty() && self.answer.doubts.is_empty() && self.answer.models.is_empty() {
            // With nothing worked out there is no clean bill to give.
            let say: String = if !self.desk.is_deck() && self.desk.sheet.parts().next().is_none() { "No circuit yet.".into() } else if self.answer.plots.is_empty() { self.empty_says() } else { "No errors or warnings from the simulation. Whether a part is over its voltage, current or power is under Ratings. Whether your limits hold with the tolerances is under Limits, Worst case.".into() };
            return div().p_4().text_color(c(t.ink_3)).child(say).into_any_element();
        }
        div().id("problems").flex().flex_col().flex_1().min_h_0().overflow_y_scroll().follows_focus().p_2()
            .children(self.answer.faults.iter().enumerate().map(|(i, x)| row(i, "circle-x", t.removed_ink, x)))
            .children(self.answer.doubts.iter().enumerate().map(|(i, x)| row(1000 + i, "alert", t.changed_ink, x)))
            .children(self.answer.models.iter().enumerate().map(|(i, x)| div().id(("model", i)).role(Role::ListItem).aria_label(SharedString::from(x.clone())).flex().flex_none().items_start().gap_2().p_2().rounded_lg().text_color(c(t.ink_3)).child(div().pt_0p5().child(icon("check", 15., c(t.added_ink)))).child(div().flex_1().child(x.clone()))))
            .into_any_element()
    }

    /// The one rail at the left of every screen of Voltage, as in every app: Start, Examples, Tools, and what is open.
    fn rail(&self, cx: &Context<Self>) -> Div {
        let t = &self.theme;
        let page = self.start.page;
        let home = self.home && self.sums.is_none() && self.captures.is_none() && self.paper.is_none();
        let me = cx.entity().downgrade();
        let to = |id: &'static str, name: &'static str, words: &'static str, p: crate::state::StartPage| {
            quarter_kit::pieces::rail_item(t, id, name, words, home && page == p, cx.listener(move |s, _, w, cx| s.to_start(p, w, cx))).into_any_element()
        };
        let mut top = vec![
            to("rail-home", "house", "Start", crate::state::StartPage::Start),
            to("rail-examples", "layout-grid", "Examples", crate::state::StartPage::Examples),
            to("rail-tools", "sliders", "Tools", crate::state::StartPage::Tools),
        ];
        if !home {
            // What is open, below the places, with room between.
            let (name, words) = if self.sums.is_some() { ("ruler", "Calculators") } else if self.captures.is_some() { ("chart-line", "Scope captures") } else if self.paper.is_some() { ("wire", "Board schematic") } else if self.chip.is_some() { ("cpu", "HDL project") } else if self.front() == crate::state::Front::Layout { ("cpu", "Board layout") } else if self.bench.is_some() { ("cpu", "KiCad file") } else { ("file", "Circuit") };
            top.push(div().h(px(quarter_kit::scale::S3)).into_any_element());
            top.push(quarter_kit::pieces::rail_item(t, "rail-open", name, words, true, |_, _, _| {}).into_any_element());
        }
        quarter_kit::pieces::rail(t, top, [quarter_kit::pieces::rail_item(t, "rail-settings", "settings", "Settings", false, move |_, _, cx| _ = me.update(cx, |s, cx| s.settings("look", cx))).into_any_element()])
    }

    /// Back to a page of Start from whatever is open. Work that is not saved asks first, in the kit's question.
    pub fn to_start(&mut self, page: crate::state::StartPage, w: &mut Window, cx: &mut Context<Self>) {
        self.start.page = page;
        if self.sums.is_some() {
            self.sums = None;
        }
        if self.captures.is_some() {
            return self.leave_captures(cx);
        }
        if self.chip.is_some() {
            if !self.save_chip(cx) {
                return cx.notify();
            }
            self.stop_chip(cx);
            self.chip = None;
        }
        // The drawing, its limits and its lab table, or the schematic: the same question as closing the window asks.
        if !self.home
            && let Some(what) = self.close_question(cx)
        {
            let me = cx.entity().downgrade();
            return quarter_kit::ask::unsaved(w, &what, move |answer, _, cx| _ = me.update(cx, |s, cx| s.left_by(answer, |s, cx| s.go_home(cx), cx)));
        }
        self.go_home(cx);
    }

    fn go_home(&mut self, cx: &mut Context<Self>) {
        (self.home, self.paper, self.bench) = (true, None, None);
        cx.notify();
    }

    fn first_page(&self, cx: &Context<Self>) -> Div {
        let t = &self.theme;
        let main = match self.start.page {
            crate::state::StartPage::Examples => self.examples_page(cx),
            crate::state::StartPage::Tools => self.tools_page(cx),
            crate::state::StartPage::Start => self.welcome(cx),
        };
        div().flex().flex_1().min_h_0().w_full().bg(c(t.bg)).child(main)
    }

    /// The calm middle of the start page: New, Open, and what was opened, by day. The kit draws it, as in every app.
    fn welcome(&self, cx: &Context<Self>) -> quarter_kit::follow::Follow {
        let t = &self.theme;
        let any = self.recent.iter().any(|f| f.exists());
        let recent = if any {
            let me = cx.entity().downgrade();
            quarter_kit::pieces::recent_by_day(t, &self.recent, |f| {
                let ext = f.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
                match ext.as_str() {
                    "kicad_pcb" => ("cpu", "KiCad board".into()),
                    "kicad_sch" => ("wire", "Board schematic".into()),
                    "v" | "sv" | "vhd" | "vhdl" => ("cpu", "Verilog or VHDL".into()),
                    "csv" | "tsv" => ("chart-line", "Curves".into()),
                    _ if f.is_dir() && Volt::is_captures(f) => ("chart-line", "Scope captures".into()),
                    _ if f.is_dir() => ("cpu", "Chip design".into()),
                    _ => ("voltage", "Circuit".into()),
                }
            }, move |f, _, cx| _ = me.update(cx, |s, cx| s.open(&f, cx)))
        } else {
            div().pt(px(8.)).flex().items_center().gap_2().text_color(c(t.ink_2)).child("New here? Open the worked example above, or").child(quarter_kit::reach(t, div().id("to-examples")).role(Role::Button).aria_label("See all examples").cursor_pointer().text_color(c(t.link)).child("see all examples.").on_click(cx.listener(|s, _, _, cx| {
                s.start.page = crate::state::StartPage::Examples;
                cx.notify();
            }))).into_any_element()
        };
        quarter_kit::pieces::welcome_with(t, START, [
            button(t, "new", "New circuit", Some("plus"), Kind::Primary, cx.listener(|s, _, _, cx| s.new_drawing(cx))).into_any_element(),
            button(t, "worked", "Open worked example", Some("chart-line"), Kind::Quiet, cx.listener(|s, _, _, cx| s.open_worked(cx))).debug_selector(|| "worked-example".into()).into_any_element(),
            button(t, "open", "Open file…", Some("folder-open"), Kind::Quiet, cx.listener(|s, _, _, cx| s.ask_open(cx))).into_any_element(),
            button(t, "start-captures", "Scope captures…", Some("chart-line"), Kind::Quiet, cx.listener(|s, _, _, cx| s.ask_captures(cx))).debug_selector(|| "start-captures".into()).into_any_element(),
        ], recent)
    }

    /// The tools, as calm tiles with one line each, behind their place on the rail.
    fn tools_page(&self, cx: &Context<Self>) -> quarter_kit::follow::Follow {
        let t = &self.theme;
        let tile = |id: &'static str, icon: &'static str, title: &'static str, about: &'static str| quarter_kit::pieces::tile_card(t, id, title, about, icon);
        div().id("tools").flex().flex_col().flex_1().min_w_0().min_h_0().overflow_y_scroll().follows_focus().px(px(40.)).pt(px(32.)).pb(px(40.))
            .child(quarter_kit::pieces::page_title(t, "Tools"))
            .child(div().pt(px(4.)).pb(px(24.)).text_color(c(t.ink_2)).child("Everything Voltage does besides drawing a circuit."))
            .child(div().flex().flex_wrap().gap(px(16.))
                .child(tile("tool-sums", "ruler", "Calculators", "Resistor dividers, RC, LED resistors and more, worked out by hand.").on_click(cx.listener(|s, _, _, cx| s.open_sums(cx))))
                .child(tile("tool-captures", "chart-line", "Scope captures", "Check a folder of CSV captures against limits.").on_click(cx.listener(|s, _, _, cx| s.ask_captures(cx))))
                .child(tile("tool-serial", "terminal", "Serial monitor", "Read and write a board's serial port, in a window of its own.").on_click(cx.listener(|_, _, _, cx| quarter_serial_ui::open("voltage", "quarter.voltage", cx))))
                .child(tile("tool-chip", "cpu", "HDL project", "Verilog or VHDL with its testbenches and waveforms.").on_click(cx.listener(|s, _, _, cx| s.ask_design(false, cx))))
                .child(tile("tool-board", "wire", "Board schematic (KiCad)", "A schematic for a PCB, saved as a KiCad file.").on_click(cx.listener(|s, _, _, cx| s.new_paper(cx)))))
    }

    /// The examples, as cards, behind their place on the rail.
    fn examples_page(&self, cx: &Context<Self>) -> quarter_kit::follow::Follow {
        let t = &self.theme;
        let picture = |sheet: quarter_schematic::Sheet| {
            let t = t.clone();
            canvas(|_, _, _| (), move |b, (), w, cx| {
                let e = whole(&quarter_schematic::Sheet { items: sheet.items.iter().filter(|i| !matches!(i, quarter_schematic::Item::Text { .. })).cloned().collect(), ..sheet.clone() }, b, 12., 0.6);
                paint_sheet(w, cx, &t, &e, &sheet, false);
            })
            .w_full()
            .h(px(104.))
        };
        let card = |id: SharedString, title: String, about: String, pic: AnyElement| {
            quarter_kit::pieces::fill_card(t, id, true).role(Role::Button).aria_label(SharedString::from(title.clone())).flex_none().w(px(232.)).p(px(8.))
                .child(div().rounded(px(12.)).bg(c(t.surface)).overflow_hidden().child(pic))
                .child(div().px(px(8.)).pt(px(12.)).pb(px(6.)).child(div().truncate().font_weight(FontWeight::SEMIBOLD).child(title)).child(div().min_h(px(36.)).text_size(px(quarter_kit::scale::LABEL)).text_color(c(t.ink_2)).child(about)))
        };
        div().id("examples").flex().flex_col().flex_1().min_w_0().min_h_0().overflow_y_scroll().follows_focus().px(px(40.)).pt(px(32.)).pb(px(40.))
            .child(div().text_size(px(quarter_kit::scale::HEAD)).font_weight(FontWeight::SEMIBOLD).child("Examples"))
            .child(div().pt(px(4.)).pb(px(24.)).text_color(c(t.ink_2)).child("Open one, change it, and see the results move."))
            .child(div().flex().flex_wrap().gap(px(16.))
                .children(SAMPLES.iter().map(|s| card(s.id.into(), s.title.into(), s.about.into(), picture(s.sheet()).into_any_element()).on_click(cx.listener(move |v, _, _, cx| v.open_sample(s, cx)))))
                .child(card("boards-sample".into(), "Sample: five boards".into(), "One folder per board. Hand each over to Entropy and see the yield: three pass, one fails, one is not checked.".into(), icon("list-todo", 40., c(t.action)).into_any_element()).on_click(cx.listener(|v, _, _, cx| v.ask_boards_sample(cx))))
                .child(card("captures-sample".into(), "Four captures, one over its limit".into(), "Made-up power-up of four boards, with limits.".into(), self.captures_preview().into_any_element()).on_click(cx.listener(|v, _, _, cx| v.ask_captures_sample(cx))))
                .child(card("tolerance-sample".into(), "Sample: Monte Carlo yield".into(), "An RC charge a hundred times with parts off by their tolerance. See the spread and how many pass.".into(), picture(voltage::samples::tolerance_run()).into_any_element()).on_click(cx.listener(|v, _, _, cx| v.open_tolerance_run(cx))))
                .child(card("netlist-sample".into(), "Sample: SPICE netlist".into(), "A filter with an op amp model, stepped over three loads, with limits. See the runs together, the worst case and the yield.".into(), icon("file", 40., c(t.action)).into_any_element()).on_click(cx.listener(|v, _, _, cx| v.open_netlist(cx))))
                .child(card("power-sample".into(), "Sample: switch-on power".into(), "Voltage and current of a made-up switch-on. The power is a channel of math, held against its limit.".into(), icon("chart-line", 40., c(t.action)).into_any_element()).on_click(cx.listener(|v, _, _, cx| v.ask_power_sample(cx))))
                .child(card("layout-sample".into(), "Sample: board layout".into(), "A small board with 12 connections left to draw. Move the components, draw the tracks, save it for KiCad.".into(), icon("cpu", 40., c(t.action)).into_any_element()).on_click(cx.listener(|v, _, _, cx| v.open_layout_sample(cx))))
                .child(card("rails-sample".into(), "Sample: rail budget".into(), "A KiCad schematic with two regulators: one gets too hot, one current is missing.".into(), icon("layers", 40., c(t.action)).into_any_element()).on_click(cx.listener(|v, _, _, cx| v.open_rails_sample(cx)))))
    }

    /// Four power-up curves and their limit, as the sample of captures shows them: one goes over.
    fn captures_preview(&self) -> impl IntoElement {
        let (t, inks) = (self.theme.clone(), quarter_kit::chart::INKS);
        canvas(|_, _, _| (), move |b, (), w, _| {
            let (x0, y0, wd, ht) = (f32::from(b.origin.x) + 18., f32::from(b.origin.y) + 16., f32::from(b.size.width) - 36., f32::from(b.size.height) - 32.);
            let at = |x: f32, y: f32| gpui::point(px(x0 + x * wd), px(y0 + (1. - y) * ht));
            let mut limit = gpui::PathBuilder::stroke(px(1.));
            limit.move_to(at(0., 0.78));
            limit.line_to(at(1., 0.78));
            if let Ok(p) = limit.build() {
                w.paint_path(p, c(t.removed_edge).opacity(0.7));
            }
            for (k, (top, rate)) in [(0.62, 9.), (0.68, 7.), (0.72, 11.), (0.9, 6.)].into_iter().enumerate() {
                let mut p = gpui::PathBuilder::stroke(px(1.6));
                for i in 0..=48 {
                    let x = i as f32 / 48.;
                    let y = top * (1. - (-(x * rate)).exp()) + if k == 3 { 0.06 * (-(x - 0.35).powi(2) * 60.).exp() } else { 0. };
                    if i == 0 { p.move_to(at(x, y)) } else { p.line_to(at(x, y)) }
                }
                if let Ok(p) = p.build() {
                    w.paint_path(p, c(inks[k % inks.len()]));
                }
            }
        })
        .w_full()
        .h(px(104.))
    }

}

impl Render for Volt {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme.clone();
        let bar = self.bar(cx);
        let me = cx.entity().downgrade();
        // Everything reads 0 because every source only has a small AC signal: said in full, with the way out. The
        // kit's toast cuts a long line, so this pill wraps.
        let flat = self.flat_to_say().map(|(text, i)| {
            let name = match self.desk.sheet.items.get(i) { Some(quarter_schematic::Item::Part(p)) => p.name().to_string(), _ => "it".into() };
            div().absolute().left_0().right_0().bottom(px(quarter_kit::scale::S5)).flex().justify_center().child(
                div().flex().items_center().gap_3().max_w(px(820.)).pl_4().pr_2().py_2().rounded(px(22.)).bg(c(quarter_kit::tokens::colour(&t, "pill"))).shadow(quarter_kit::look::float_shadow(&t))
                    .child(icon("info", 17., c(t.ink_2)))
                    .child(div().flex_1().min_w_0().whitespace_normal().child(text))
                    .child(button(&t, "make-sine", format!("Make {name} a 1 kHz sine"), Some("chart-line"), Kind::Quiet, cx.listener(move |s, _, _, cx| s.make_sine(i, cx))))
                    .child(quarter_kit::icon_button(&t, "flat-x", "x", "Close", false, cx.listener(|s, _, _, cx| {
                        s.flat_note = None;
                        cx.notify();
                    }))),
            ).into_any_element()
        });
        let notice = self.notice.clone().map(|(text, good)| {
            // Good news is a toast that goes by itself (state::say); a problem stays until it is closed.
            quarter_kit::pieces::toast(&t, SharedString::from(format!("toast {text}")), if good { "circle-check" } else { "alert" }, text, None, Some(Box::new(move |_, cx| {
                _ = me.update(cx, |s, cx| {
                    s.notice = None;
                    cx.notify();
                })
            })))
        });
        let body = if let Some(s) = &self.sums {
            self.sums_page(s, cx).into_any_element()
        } else if let Some(k) = &self.captures {
            self.captures_page(k, f32::from(window.viewport_size().width), cx).into_any_element()
        } else if let Some(p) = &self.paper {
            self.paper_page(p, f32::from(window.viewport_size().width), cx).into_any_element()
        } else if self.home {
            self.first_page(cx).into_any_element()
        } else if let Some(d) = &self.bench {
            self.board_page(d, cx).into_any_element()
        } else if let Some(k) = &self.chip {
            self.chip_page(k, cx).into_any_element()
        } else {
            let first = self.answer.faults.first().cloned();
            quarter_kit::dock::split(&t).flex_1().min_w_0().min_h_0()
                .child(if self.desk.is_deck() { self.curve_list(cx) } else { self.parts(cx) })
                .child(
                    quarter_kit::dock::split(&t).flex_col().flex_1().min_w_0().min_h_0()
                        .child(
                            quarter_kit::dock::region(&t).relative().flex_1().min_h_0().overflow_hidden().map(|d| if self.desk.is_deck() { d.child(self.deck_page(cx)) } else { d.child(self.sheet(cx)).child(self.tools(cx)) }).children(first.map(|f| {
                                // A fault is a toast with a Show action that picks the part, not a red bar. It is above the
                                // tools and never in their place: "the circuit has no ground" needs the ground tool.
                                let (me, part) = (cx.entity().downgrade(), f.part);
                                let show: Option<(&'static str, Box<dyn Fn(&mut Window, &mut gpui::App)>)> = part.map(|p| ("Show", Box::new(move |_: &mut Window, cx: &mut gpui::App| {
                                    _ = me.update(cx, |s, cx| {
                                        s.desk.picked = [p].into();
                                        s.picked(cx);
                                    });
                                }) as Box<dyn Fn(&mut Window, &mut gpui::App)>));
                                div().absolute().top_0().left_0().right_0().bottom(px(crate::sheet::TOOLS_ROOM)).child(quarter_kit::pieces::toast(&t, SharedString::from(format!("fault {}", f.text)), "alert", f.text, show, None))
                            })),
                        )
                        .child(self.below(cx)),
                )
                .child(self.side(cx))
                .into_any_element()
        };
        let inside = div().size_full().flex().flex_col().child(quarter_kit::title_bar(&t, window, bar)).child(div().flex().flex_1().min_h_0().child(self.rail(cx)).child(div().relative().flex().flex_1().min_w_0().min_h_0().bg(c(if self.home { t.bg } else { quarter_kit::tokens::colour(&t, "canvas") })).when(!self.home, |d| d.pr(px(quarter_kit::scale::GAP)).pb(px(quarter_kit::scale::GAP))).child(body).children(flat.or(notice)))).child(quarter_kit::status::status_bar(&t, std::iter::empty(), std::iter::empty()));
        quarter_kit::frame(
            &t,
            window,
            div().id("voltage").role(Role::Application).aria_label("Voltage").key_context("Voltage").track_focus(&self.focus).on_key_down(cx.listener(|s, e, w, cx| s.key(e, w, cx))).on_drop(cx.listener(|s, p: &gpui::ExternalPaths, _, cx| if let Some(f) = p.paths().first() { s.open(f, cx) })).size_full().text_color(c(t.ink)).font_family(t.font_ui).text_size(px(quarter_kit::scale::BODY)).child(inside),
        )
    }
}


#[cfg(test)]
mod layout_tests {
    /// The shell is the same as in every app: the kit's start, Settings once at the foot of the rail and never in the
    /// title bar, and the rail beside every page.
    #[test]
    fn the_start_settings_and_rail_are_the_same_as_in_every_app() {
        let all = [include_str!("view.rs"), include_str!("paper.rs"), include_str!("chip.rs"), include_str!("board.rs"), include_str!("captures.rs"), include_str!("sums.rs")].map(|s| s.split("#[cfg(test)]").next().unwrap());
        assert!(all[0].contains("quarter_kit::pieces::welcome_with("), "the kit's start page");
        assert!(all.iter().all(|s| !s.contains("bar_buttons(")), "Settings is not in the title bar");
        assert_eq!(all.iter().map(|s| s.matches("\"rail-settings\"").count()).sum::<usize>(), 1, "Settings once, at the foot of the rail");
        assert!(all[0].contains(".child(self.rail(cx)).child("), "one rail beside every page");
    }

    /// The start page says which button takes a file and which one a folder, by the words on the two buttons.
    #[test]
    fn the_start_page_names_the_button_for_a_file_and_the_one_for_a_folder() {
        let code = include_str!("view.rs").split("#[cfg(test)]").next().unwrap();
        for (button, takes) in [("Open file…", "one CSV"), ("Scope captures…", "the folder")] {
            assert!(super::START.contains(&format!("{button} takes {takes}")) && code.contains(&format!("\"{button}\", Some(")), "{button}");
        }
    }

    /// The note with its "Make V1 a sine" button lay over the calculators, the captures and every other page.
    #[gpui::test]
    fn the_note_about_a_drawing_stays_off_other_pages(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| quarter_kit::settings::init("Voltage", &[], cx));
        let (v, cx) = cx.add_window_view(|window, cx| crate::state::Volt::new(None, window, cx));
        v.update(cx, |v, cx| {
            v.new_drawing(cx);
            v.flat_note = Some(("V1 only has a small AC signal.".into(), 0));
            assert!(v.flat_to_say().is_some());
            v.open_sums(cx);
            assert!(v.flat_to_say().is_none());
        });
    }

    /// One window from the kit, as in Kernel and Statics: the build at the bottom left in the kit's status bar, regions
    /// split by lines and not cards, every text a size of the one scale.
    #[test]
    fn the_window_is_one_layout_from_the_kit() {
        let sources: [(&str, &str); 16] = [
        ("beside.rs", include_str!("beside.rs")),
        ("board.rs", include_str!("board.rs")),
        ("captures.rs", include_str!("captures.rs")),
        ("chip.rs", include_str!("chip.rs")),
        ("limits.rs", include_str!("limits.rs")),
        ("main.rs", include_str!("main.rs")),
        ("ratings.rs", include_str!("ratings.rs")),
        ("spread.rs", include_str!("spread.rs")),
        ("paper.rs", include_str!("paper.rs")),
        ("route.rs", include_str!("route.rs")),
        ("sheet.rs", include_str!("sheet.rs")),
        ("side.rs", include_str!("side.rs")),
        ("state.rs", include_str!("state.rs")),
        ("sums.rs", include_str!("sums.rs")),
        ("tune.rs", include_str!("tune.rs")),
        ("view.rs", include_str!("view.rs")),
        ];
        let view = include_str!("view.rs").split("#[cfg(test)]").next().unwrap();
        assert!(view.contains("quarter_kit::status::status_bar("), "Voltage: the status bar, with the version");
        for (name, src) in sources {
            let src = src.split("#[cfg(test)]").next().unwrap();
            assert_eq!(quarter_kit::scale::off_scale(src), Vec::<String>::new(), "Voltage {name}");
            assert!(!src.contains("card(t)") && !src.contains("card(&t)"), "Voltage {name}: a card");
            assert!(!src.contains("In development"), "Voltage {name}: the version is said, not a word for it");
        }
    }
}
