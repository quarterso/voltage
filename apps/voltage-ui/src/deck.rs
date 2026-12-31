//! A netlist in front: its text where a drawing has its sheet, and at the left the curves of the run, since there is no wire
//! to click on. Runs, limits, the worst case and the report are those of a drawing.

use gpui::{AnyElement, Context, Div, Entity, Role, SharedString, div, prelude::*, px};
use quarter_kit::FollowsFocus;
use quarter_kit::area::{Area, AreaEvent, Tongue};
use quarter_kit::{c, small_title};
use quarter_shell::theme::Theme;

use crate::state::Volt;

/// What is said to a tool that needs a drawing.
const NO_DRAWING: &str = "This is a netlist, so there is no sheet to draw on. Change a line of its text, and it is worked out again.";

/// The most curves that the list at the left holds.
const MOST_NAMES: usize = 400;

pub fn area(theme: &Theme, cx: &mut Context<Volt>) -> Entity<Area> {
    let a = cx.new(|cx| Area::new("", "The netlist, a part on each line", Tongue::Plain, theme.clone(), cx));
    cx.subscribe(&a, |s: &mut Volt, _, e, cx| match e {
        AreaEvent::Changed => s.deck_typed(cx),
        AreaEvent::Run => s.run(std::time::Duration::ZERO, cx),
    })
    .detach();
    a
}

impl Volt {
    /// The text in the box is the netlist now. The file keeps its own line ends.
    fn deck_typed(&mut self, cx: &mut Context<Self>) {
        let Some(was) = self.desk.sheet.deck_text().map(String::from) else { return };
        let now = self.deck.read(cx).text().to_string();
        if was.replace("\r\n", "\n") == now {
            return;
        }
        let now = if was.contains("\r\n") { now.replace('\n', "\r\n") } else { now };
        self.desk.sheet = self.desk.sheet.with_deck_text(&now);
        self.desk.version += 1;
        // The boxes at the right are of the line that says what to work out, and it may be another one now.
        self.picked(cx);
        self.changed(cx);
    }

    /// The box shows the netlist that is in front, also when something else than typing changed it.
    pub(crate) fn deck_agrees(&mut self, fresh: bool, cx: &mut Context<Self>) {
        let Some(text) = self.desk.sheet.deck_text().map(|t| t.replace("\r\n", "\n")) else { return };
        if fresh {
            self.deck.update(cx, |a, cx| a.load(&text, cx));
        } else if self.deck.read(cx).text() != text {
            self.deck.update(cx, |a, cx| a.set(&text, cx));
        }
    }

    /// Picks a line of the netlist, counted from 0.
    pub(crate) fn deck_line(&mut self, n: usize, cx: &mut Context<Self>) {
        self.deck.update(cx, |a, cx| a.line(n + 1, cx));
        cx.notify();
    }

    /// True when a command needs a drawing and a netlist is in front: it is said, and nothing is done.
    pub(crate) fn deck_refuses(&mut self, id: &str, cx: &mut Context<Self>) -> bool {
        let draws = id.starts_with("part.") || id.starts_with("tool.") || matches!(id, "edit.turn" | "edit.flip" | "edit.delete" | "edit.cut" | "edit.copy" | "edit.paste" | "edit.select-all" | "edit.value-up" | "edit.value-down");
        if draws && self.desk.is_deck() && self.front() == crate::state::Front::Circuit {
            self.say(NO_DRAWING, false, cx);
            return true;
        }
        false
    }

    /// The example of a netlist, with its op amp in the same text.
    pub fn open_netlist(&mut self, cx: &mut Context<Self>) {
        if self.ask_before_leaving(cx, |s, cx| s.open_netlist(cx)) {
            return;
        }
        if self.may_leave(cx) {
            self.show(voltage::deck::example(), "Low-pass netlist".into(), None, cx);
        }
    }

    /// The netlist, in the place of the sheet.
    pub fn deck_page(&self, _: &Context<Self>) -> AnyElement {
        let t = &self.theme;
        let n = self.deck_lines();
        div().id("deck").debug_selector(|| "deck".into()).size_full().flex().flex_col().gap_1().p_2()
            .child(div().flex().flex_none().items_center().gap_2().child(small_title(t, "Netlist")).child(div().flex_1().min_w_0().truncate().text_size(px(quarter_kit::scale::NOTE)).text_color(c(t.ink_3)).child(format!("{n} lines. Its model files are looked for beside it."))))
            .child(div().flex_1().min_h_0().rounded_lg().bg(c(t.surface_hover)).p_1p5().font_family(t.font_mono).text_size(px(quarter_kit::scale::LABEL)).child(self.deck.clone()))
            .into_any_element()
    }

    fn deck_lines(&self) -> usize {
        self.desk.sheet.deck_text().map_or(0, |t| t.lines().count())
    }

    /// The names of the curves of this run, each once, however many runs a `.step` has.
    pub(crate) fn curve_names(&self) -> Vec<String> {
        let Some(p) = self.plot().or_else(|| self.rest()) else { return vec![] };
        let mut out: Vec<String> = vec![];
        let mut seen = std::collections::HashSet::new();
        for s in p.series.iter().filter(|s| !s.inner) {
            let name = s.name.split(" [").next().unwrap_or(&s.name);
            if seen.insert(name.to_ascii_lowercase()) {
                out.push(name.to_string());
            }
        }
        out
    }

    /// The curves at the left of a netlist. A press shows one or takes it away.
    pub fn curve_list(&self, cx: &Context<Self>) -> Div {
        let t = &self.theme;
        let names = self.curve_names();
        // With only a point of rest there is nothing to draw: the numbers stand below.
        let drawn = self.plot().is_some();
        let all = names.len();
        let mut rows: Vec<AnyElement> = vec![];
        for (title, volts) in [("Voltages", true), ("Currents", false)] {
            let of: Vec<&String> = names.iter().take(MOST_NAMES).filter(|n| n.starts_with("V(") == volts).collect();
            if of.is_empty() {
                continue;
            }
            rows.push(div().px_2().pt_2().pb_0p5().child(small_title(t, title)).into_any_element());
            for name in of {
                let on = self.traces.iter().any(|x| x.on && x.name.eq_ignore_ascii_case(name));
                let name = name.clone();
                let ink = self.ink_of(&name).unwrap_or(t.ink_3);
                rows.push(
                    quarter_kit::reach(t, div().id(SharedString::from(format!("curve {name}")))).debug_selector({
                        let name = name.clone();
                        move || format!("curve {name}")
                    })
                    .role(Role::Button).aria_label(SharedString::from(format!("{} {name}", if on { "Hide" } else { "Show" }))).flex().flex_none().items_center().gap_2().h(px(26.)).px_2().mx_1().rounded_md()
                    .when(on, |d| d.bg(c(t.surface_selected)))
                    .when(drawn, |d| d.cursor_pointer().when(!on, |d| d.hover(|h| h.bg(c(t.surface_hover)))))
                    .child(div().flex_none().size(px(7.)).rounded_full().bg(c(ink)))
                    .child(div().flex_1().min_w_0().truncate().font_family(t.font_mono).text_size(px(quarter_kit::scale::LABEL)).child(name.clone()))
                    .on_click(cx.listener(move |s, _, _, cx| if s.plot().is_some() { s.toggle_trace(&name, cx) }))
                    .into_any_element(),
                );
            }
        }
        let quiet = |text: String| div().flex_none().px_2().pt_2().text_size(px(quarter_kit::scale::NOTE)).text_color(c(t.ink_3)).child(text);
        quarter_kit::dock::region(t).flex().flex_col().flex_none().w(px(206.)).min_h_0()
            .child(div().id("curve-names").flex().flex_col().flex_1().min_h_0().overflow_y_scroll().follows_focus().pb_2()
                .children(rows)
                .when(all == 0, |d| d.child(quiet("The curves of the run are listed here.".into())))
                .when(all > MOST_NAMES, |d| d.child(quiet(format!("And {} more. Add one by its name with Add a curve.", all - MOST_NAMES)))))
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::time::Duration;

    use quarter_report::limits::Answer as Held;

    use super::*;
    use crate::state::Below;

    fn settle(cx: &mut gpui::VisualTestContext) {
        cx.executor().advance_clock(Duration::from_secs(5));
        cx.run_until_parked();
    }

    fn window(cx: &mut gpui::TestAppContext) -> (Entity<Volt>, &mut gpui::VisualTestContext) {
        cx.update(|cx| quarter_kit::settings::init("Voltage", &[], cx));
        cx.add_window_view(|window, cx| Volt::new(None, window, cx))
    }

    /// The files of the example in a folder of their own.
    fn folder(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("voltage-ui-deck-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../voltage/examples/netlist");
        for f in ["low-pass.cir", "low-pass-random.cir", "opx1.lib"] {
            std::fs::copy(from.join(f), d.join(f)).unwrap();
        }
        d
    }

    /// The whole job, from the file to the page: a netlist whose `.lib` line names a folder of another computer, an op amp in
    /// PSpice's words, a `.step`, `.meas` lines with limits, the curves of the sweep together, the worst case with its yield, a
    /// change of the text, and the report.
    #[gpui::test]
    fn a_netlist_goes_from_its_file_to_its_report(cx: &mut gpui::TestAppContext) {
        let dir = folder("job");
        let file = dir.join("low-pass.cir");
        let (v, cx) = window(cx);
        v.update(cx, |v, cx| v.open(&file, cx));
        settle(cx);
        v.read_with(cx, |v, cx| {
            assert!(v.answer.faults.is_empty(), "{:?}", v.answer.faults);
            assert!(!v.desk.is_dirty() && v.deck.read(cx).text().starts_with("Low-pass filter of second order"));
            assert!(v.answer.doubts.iter().any(|d| d.text.contains("opx1.lib beside the circuit was read")), "{:?}", v.answer.doubts);
            assert!(v.answer.models.iter().any(|m| m.contains("OPX1")), "{:?}", v.answer.models);
            // V(out) of the .probe line, once for each load, and nothing else.
            let shown: Vec<String> = v.chart.read(cx).curves.iter().filter(|c| c.unit == "dB").map(|c| c.name.to_string()).collect();
            assert_eq!(shown, ["V(out) [RLOAD=2k]", "V(out) [RLOAD=10k]", "V(out) [RLOAD=100k]"]);
            assert!(v.curve_names().iter().any(|n| n == "V(b)") && !v.curve_names().iter().any(|n| n.contains("X1.")), "{:?}", v.curve_names());
            let held: Vec<&Held> = v.limits.verdicts.iter().map(|x| &x.answer).collect();
            assert!(held.len() == 6 && held.iter().all(|h| **h == Held::Held), "{:?}", v.limits.verdicts);
        });
        // By hand 1023 Hz.
        let fc: Vec<f64> = v.read_with(cx, |v, _| v.answer.meas.iter().filter(|m| m.m.name == "fc").map(|m| m.m.value.unwrap()).collect());
        assert!(fc.len() == 3 && fc.iter().all(|f| (f - 1023.).abs() < 10.), "{fc:?}");
        // One more curve by a press at the left.
        let place = cx.debug_bounds("curve V(b)").expect("V(b) is in the list");
        cx.simulate_click(place.center(), gpui::Modifiers::none());
        settle(cx);
        assert!(v.read_with(cx, |v, _| v.traces.iter().any(|t| t.name == "V(b)" && t.on)));
        // The worst case varies the four parts of the netlist, and fails: with R1, R2 and C2 low the corner goes over 1060 Hz.
        v.update(cx, |v, cx| v.run_spread(cx));
        settle(cx);
        v.read_with(cx, |v, _| {
            assert_eq!(v.spread.refused, None);
            let w = v.spread.result.as_ref().expect("a result");
            assert_eq!(w.parts.vary.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["R1", "R2", "C1", "C2"]);
            assert!(w.failed() > 0 && w.yield_words().is_some_and(|y| y.contains("random runs")), "{}", w.headline());
        });
        let report = v.read_with(cx, |v, _| {
            let r = crate::sim_out::simulation_report(&v.title, v.file.as_deref(), None, &v.answer);
            let r = crate::sim_out::with_limits(r, &v.limits.verdicts, v.limits.count, &v.limits.bad, &v.limits.unread_in_drawing);
            crate::sim_out::with_worst(crate::sim_out::with_spread(r, &v.answer, &v.limits.verdicts), v.spread.result.as_ref().unwrap())
        });
        let page = quarter_report::page::page(&report);
        for word in ["V(out), 3 runs together", "Spread over the runs", "Worst case of the tolerances", "a yield of", "FAIL", "OPX1", "low-pass.cir"] {
            assert!(page.contains(word), "{word}");
        }
        assert!(quarter_report::book::book(&report).is_ok());
        // Typed in the text: R1 of 20k moves the corner, and the answer is of the new text.
        v.update(cx, |v, cx| {
            let text = v.deck.read(cx).text().replace("R1 in a 10k", "R1 in a 20k");
            v.deck.update(cx, |a, cx| a.set_by_automation(&text, cx));
        });
        settle(cx);
        assert!(v.read_with(cx, |v, _| v.desk.is_dirty() && v.spread.result.is_none()));
        v.update(cx, |v, cx| v.run(Duration::ZERO, cx));
        settle(cx);
        v.read_with(cx, |v, _| assert!(v.answer.netlist.contains("R1 in a 20k") && v.limits.verdicts.iter().any(|x| x.answer == Held::Crossed), "{:?}", v.limits.verdicts));
        // Saved, it is the same file with that one change.
        let before = std::fs::read_to_string(&file).unwrap();
        v.update(cx, |v, cx| v.save_to(&file, cx));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), before.replace("R1 in a 10k", "R1 in a 20k"));
        assert!(v.read_with(cx, |v, _| !v.desk.is_dirty()));
        std::fs::remove_dir_all(&dir).ok();
    }

    /// PSpice's way: `DEV` in the models and `.MC 100`. The panel has the spread and the yield, and all runs are drawn.
    #[gpui::test]
    fn a_monte_carlo_netlist_shows_its_yield(cx: &mut gpui::TestAppContext) {
        let dir = folder("random");
        let (v, cx) = window(cx);
        v.update(cx, |v, cx| v.open(&dir.join("low-pass-random.cir"), cx));
        settle(cx);
        v.read_with(cx, |v, cx| {
            assert!(v.answer.faults.is_empty(), "{:?}", v.answer.faults);
            let s = voltage::meas_stats::over(&v.answer.meas, &v.limits.verdicts);
            assert!(s.len() == 1 && s[0].found == 100 && s[0].passed + s[0].failed == 100 && s[0].passed > 50 && s[0].sd > 1., "{s:?}");
            assert_eq!(v.chart.read(cx).curves.iter().filter(|c| c.unit == "dB").count(), 100);
        });
        std::fs::remove_dir_all(&dir).ok();
    }

    /// What is no netlist, or a broken one, is said, and the window goes on.
    #[gpui::test]
    fn a_broken_netlist_is_said_and_not_a_crash(cx: &mut gpui::TestAppContext) {
        let dir = folder("broken");
        let (v, cx) = window(cx);
        for (name, text, word) in [
            ("missing.cir", "t\n.lib gone.lib\nX1 a 0 OPA\nV1 a 0 1\n.end\n", "gone.lib"),
            ("nomodel.net", "t\nV1 a 0 1\nQ1 a a 0 QNONE\n.op\n.end\n", "QNONE"),
            ("half.sp", "t\nV1 a 0 1\nR1 a\n.op\n.end\n", "R1"),
            ("noise.cir", "t\n)))) {{{{ '' = = +\n+ +\n.end\n", ""),
        ] {
            let f = dir.join(name);
            std::fs::write(&f, text).unwrap();
            v.update(cx, |v, cx| v.open(&f, cx));
            settle(cx);
            let said = v.read_with(cx, |v, _| v.answer.faults.iter().map(|f| f.text.clone()).collect::<Vec<_>>().join(" | "));
            assert!(!said.is_empty() && said.contains(word), "{name}: {said}");
            assert!(v.read_with(cx, |v, _| v.answer.plots.is_empty()));
        }
        std::fs::write(dir.join("board.net"), "(export (version \"E\"))\n").unwrap();
        v.update(cx, |v, cx| v.open(&dir.join("board.net"), cx));
        settle(cx);
        assert!(v.read_with(cx, |v, _| v.notice.as_ref().is_some_and(|n| n.0.contains("KiCad"))));
        std::fs::remove_dir_all(&dir).ok();
    }

    /// The tools of a drawing say why they do nothing, and the netlist keeps its text.
    #[gpui::test]
    fn a_drawing_tool_leaves_a_netlist_alone(cx: &mut gpui::TestAppContext) {
        let (v, cx) = window(cx);
        v.update(cx, |v, cx| v.open_netlist(cx));
        settle(cx);
        let before = v.read_with(cx, |v, _| v.desk.sheet.clone());
        for id in ["part.res", "tool.wire", "edit.select-all", "edit.delete"] {
            v.update_in(cx, |v, w, cx| v.command(id, w, cx));
        }
        settle(cx);
        v.update(cx, |v, cx| {
            assert!(v.desk.sheet == before && v.notice.as_ref().is_some_and(|n| n.0 == NO_DRAWING));
            v.show_below(Below::Problems, cx);
        });
        settle(cx);
    }
}
