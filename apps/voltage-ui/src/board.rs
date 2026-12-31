//! The page of a KiCad board or schematic: look at it layer by layer, find a part, and press a track to see all of its
//! net and who hangs on it. A board is changed with the tools of `crate::route`; a schematic is only read here.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui::{AnyElement, Context, Div, Entity, FontWeight, Role, SharedString, div, prelude::*, px, relative};
use quarter_kit::FollowsFocus;
use quarter_kit::input::{Input, InputEvent};
use quarter_kit::plan::{PlanEvent, PlanView};
use quarter_kit::{Kind, button, c, icon, small_title};
use voltage::plan::{self, Board};

use crate::state::Volt;

pub struct Bench {
    pub title: String,
    pub path: PathBuf,
    pub(crate) board: Arc<Board>,
    /// The numbers of a schematic, or why there are none.
    count: Result<plan::Count, String>,
    /// Why it cannot be edited here.
    why: String,
    pub(crate) view: Entity<PlanView>,
    find: Entity<Input>,
    /// For each net, the parts that hang on it and how long its tracks are, worked out once.
    pub(crate) nets: Vec<(Vec<String>, f32)>,
    /// A board that can be changed, with its tools. None for a schematic, and for a board that is only read.
    pub edit: Option<crate::route::Edit>,
    /// The Board check of the project, where there is a board to hold it against.
    pub check: Option<voltage::board_check::Report>,
    /// The schematic with its sheets, simulated at rest: the lines to read, and the circuit. Or why it could not be.
    pub sim: Option<Result<(Vec<String>, quarter_schematic::Sheet), String>>,
    /// The BOM of the schematic with its sheets, once it is asked for. Or why there is none.
    pub bom: Option<Result<voltage::bom_out::Made, String>>,
    /// The rail budget of the schematic, once it is asked for. Or why there is none.
    pub rails: Option<Result<voltage::rail_budget::Budget, String>>,
    /// Where a current is typed for `rail-budget.txt`.
    entry: Entity<Input>,
}

impl Bench {
    pub fn dress(&self, t: &quarter_shell::theme::Theme, cx: &mut Context<Volt>) {
        let t = t.clone();
        self.find.update(cx, |i, _| i.theme = t.clone());
        self.entry.update(cx, |i, _| i.theme = t.clone());
        if let Some(x) = &self.edit {
            x.dress(&t, cx);
        }
        self.view.update(cx, |v, cx| {
            v.theme = t;
            v.again(cx);
        });
    }
}

/// Who hangs on each net, and the millimetres of track.
pub(crate) fn nets(b: &Board) -> Vec<(Vec<String>, f32)> {
    let mut out: Vec<(Vec<String>, f32)> = vec![(vec![], 0.); b.plan.nets.len()];
    for i in &b.plan.items {
        let Some(n) = out.get_mut(i.net as usize).filter(|_| i.net != 0) else { continue };
        if let Some(p) = (i.part as usize).checked_sub(1).and_then(|p| b.plan.parts.get(p)).filter(|p| !p.name.is_empty() && !n.0.contains(&p.name)) {
            n.0.push(p.name.clone());
        }
        if let (quarter_plan::Shape::Line { points, .. }, 0) = (&i.shape, i.part) {
            n.1 += points.windows(2).map(|w| (w[1].0 - w[0].0).hypot(w[1].1 - w[0].1)).sum::<f32>();
        }
    }
    out.iter_mut().for_each(|n| n.0.sort_by(|a, b| order(a).cmp(&order(b))));
    out
}

/// R2 comes before R10.
fn order(name: &str) -> (String, u32, String) {
    let letters: String = name.chars().take_while(|c| !c.is_ascii_digit()).collect();
    let n = name[letters.len()..].chars().take_while(char::is_ascii_digit).collect::<String>().parse().unwrap_or(0);
    (letters, n, name.into())
}

impl Volt {
    pub fn is_kicad(f: &Path) -> bool {
        f.extension().is_some_and(|e| e.eq_ignore_ascii_case("kicad_pcb") || e.eq_ignore_ascii_case("kicad_sch"))
    }

    /// The file that opens a KiCad project named by its folder or its .kicad_pro: its schematic, or else its board.
    pub fn project_file(f: &Path) -> Option<PathBuf> {
        let named = f.extension().is_some_and(|e| e.eq_ignore_ascii_case("kicad_pro"));
        if !named && !(f.is_dir() && !Self::is_captures(f)) {
            return None;
        }
        let p = voltage::board_check::find(f).ok()?;
        p.sch.or(p.pcb)
    }

    pub fn open_board(&mut self, f: &Path, cx: &mut Context<Self>) {
        let path = f.to_path_buf();
        self.opened += 1;
        let (opened, captures) = (self.opened, self.captures_opened);
        // A large board is tens of megabytes of text.
        let work = cx.background_spawn(async move {
            let text = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
            let b = plan::read(&text)?;
            let n = nets(&b);
            let dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
            let count = plan::count(&text, &voltage::work::beside(&dir));
            let locked = quarter_board::Doc::read(text.as_bytes()).ok().and_then(|d| d.locked().map(String::from));
            // The checks read the files again, beside this one: a project with a board has its verdict.
            let check = voltage::board_check::find(&path).ok().filter(|p| p.pcb.is_some()).and_then(|_| voltage::board_check::check(&path).ok());
            let edit = b.board.then(|| voltage::board_edit::Editor::read(text.as_bytes(), voltage::board_edit::Rules::beside(&path)));
            let why = if let Some(edit) = &edit {
                match edit {
                    Ok(_) => format!("Save writes this file. The board as you opened it is kept beside it as {}.before.", path.file_name().unwrap_or_default().to_string_lossy()),
                    Err(e) => format!("Read-only. {}.", e.trim_end_matches('.')),
                }
            } else { locked.unwrap_or_else(|| format!("Read-only. {} To change it, edit a copy. The original is not changed.", quarter_board::doc::WHY)) };
            Ok::<_, String>((path, b, n, count, why, check, edit.and_then(Result::ok)))
        });
        let name = f.file_name().unwrap_or_default().to_string_lossy().into_owned();
        cx.spawn(async move |this, cx| {
            let out = work.await;
            this.update(cx, |s, cx| {
                if (s.opened, s.captures_opened) != (opened, captures) {
                    return;
                }
                match out {
                    // The drawing behind may have been changed while the file was read.
                    Ok(_) if !s.may_leave(cx) => {}
                    Ok((path, b, nets, count, why, check, edit)) => s.show_board(name, path, b, nets, (count, why), check, edit, cx),
                    Err(e) => s.say(format!("Could not open {name}: {e}."), false, cx),
                }
            })
            .ok();
        })
        .detach();
    }

    #[allow(clippy::too_many_arguments)]
    fn show_board(&mut self, title: String, path: PathBuf, b: Board, nets: Vec<(Vec<String>, f32)>, (count, why): (Result<plan::Count, String>, String), check: Option<voltage::board_check::Report>, edit: Option<voltage::board_edit::Editor>, cx: &mut Context<Self>) {
        // What is opened is shown, and not behind the captures page (gate blocker 6, trigger B).
        self.captures = None;
        let (theme, plan) = (self.theme.clone(), Arc::new(b.plan.clone()));
        let view = cx.new(|_| PlanView::new(theme.clone(), plan));
        let entry = cx.new(|cx| Input::new("Add a current: U3 120 mA", theme.clone(), cx));
        cx.subscribe(&entry, |s: &mut Self, _, e, cx| {
            if matches!(e, InputEvent::Enter { .. }) {
                s.add_to_rail_budget(cx);
            }
        })
        .detach();
        cx.subscribe(&view, |s: &mut Self, _, e: &PlanEvent, cx| s.board_hand(e, cx)).detach();
        let edit = edit.map(|e| crate::route::Edit::new(e, &path, &theme, cx));
        let find = cx.new(|cx| Input::new(if b.board { "Find a component or net" } else { "Find a component" }, theme, cx));
        cx.subscribe(&find, |s: &mut Self, _, e, cx| {
            if matches!(e, InputEvent::Changed) {
                // What was typed whole is shown at once.
                let Some(d) = &s.bench else { return };
                let text = d.find.read(cx).text().trim().to_string();
                let (p, n) = (d.board.plan.parts.iter().position(|p| p.name.eq_ignore_ascii_case(&text)), d.board.plan.nets.iter().position(|n| !n.is_empty() && n.trim_start_matches('/').eq_ignore_ascii_case(&text)));
                if let Some(at) = p.map(|p| (0, p as u32 + 1)).or(n.map(|n| (n as u32, 0))) {
                    d.view.update(cx, |v, cx| v.light(at.0, at.1, cx));
                }
                cx.notify();
            }
        })
        .detach();
        self.remember(&path);
        (self.chip, self.sums) = (None, None);
        // A schematic with a plan of its rails beside it shows its budget at once.
        let planned = !b.board && voltage::rail_budget::plan_beside(&path).is_file();
        self.bench = Some(Bench { title, path, board: Arc::new(b), count, why, view, find, nets, edit, check, sim: None, bom: None, rails: None, entry });
        (self.home, self.notice) = (false, None);
        if planned {
            self.rail_budget(cx);
        }
        self.layout_begins(cx);
        cx.notify();
    }

    /// Works the open schematic out at rest, with all the sheets below it. The file is only read.
    pub fn simulate_board(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.bench.as_ref().filter(|b| !b.board.board).map(|b| b.path.clone()) else { return };
        let (opened, from) = (self.opened, path.clone());
        let title = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let work = cx.background_spawn(async move {
            voltage::bring::file(&path, &[]).map(|(b, said)| {
                let at = b.on_the_sheet(&said);
                ((said.text(&title).lines().map(|l| l.trim().to_string()).collect::<Vec<String>>(), b.sheet), at)
            })
        });
        cx.spawn(async move |this, cx| {
            let (out, at) = match work.await {
                Ok((sim, at)) => (Ok(sim), at),
                Err(e) => (Err(e), vec![]),
            };
            this.update(cx, |s, cx| {
                // Another file can be open by now, and this answer is not about it.
                if let Some(b) = s.bench.as_mut().filter(|b| s.opened == opened && b.path == from) {
                    b.sim = Some(out);
                    // Written on the schematic where each net runs. The view stays where it was.
                    let drawn = Arc::new(plan::with_voltages(&b.board.plan, &at));
                    b.view.update(cx, |v, cx| {
                        v.plan = drawn;
                        v.again(cx);
                    });
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// The made-up board of the rail budget, from a folder of its own in the temporary folder.
    pub fn open_rails_sample(&mut self, cx: &mut Context<Self>) {
        match voltage::rail_budget::put_sample(&std::env::temp_dir().join("quarter-voltage-example")) {
            Ok(_) if self.ask_before_leaving(cx, |s, cx| s.open_rails_sample(cx)) => {}
            Ok(f) => self.open_board(&f, cx),
            Err(e) => self.say(e, false, cx),
        }
    }

    /// The rail budget of the open schematic, with all the sheets below it and `rail-budget.txt` beside it.
    pub fn rail_budget(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.bench.as_ref().filter(|b| !b.board.board).map(|b| b.path.clone()) else { return };
        let (opened, from) = (self.opened, path.clone());
        let work = cx.background_spawn(async move { voltage::rail_budget::file(&path) });
        cx.spawn(async move |this, cx| {
            let out = work.await;
            this.update(cx, |s, cx| {
                if let Some(b) = s.bench.as_mut().filter(|b| s.opened == opened && b.path == from) {
                    b.rails = Some(out);
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// Writes the typed line into `rail-budget.txt` and works the budget out again. A line that is not understood stays in
    /// its field, and nothing is written.
    pub fn add_to_rail_budget(&mut self, cx: &mut Context<Self>) {
        let Some(d) = self.bench.as_ref().filter(|b| !b.board.board) else { return };
        let (path, line) = (d.path.clone(), d.entry.read(cx).text().trim().to_string());
        match voltage::rail_budget::add(&path, &line) {
            Ok(b) => {
                if let Some(d) = self.bench.as_mut() {
                    d.rails = Some(Ok(b));
                    d.entry.update(cx, |i, cx| i.set("", cx));
                }
                self.say(format!("Added to {}: {line}", voltage::rail_budget::PLAN), true, cx);
            }
            Err(e) => self.say(format!("Not added. {e}."), false, cx),
        }
        cx.notify();
    }

    pub fn copy_rail_budget(&mut self, cx: &mut Context<Self>) {
        let Some(Ok(b)) = self.bench.as_ref().and_then(|d| d.rails.as_ref()) else { return };
        let text = b.text();
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
        self.say("Copied the rail budget as text. It pastes into a spreadsheet as columns.", true, cx);
    }

    pub fn save_rail_budget(&mut self, cx: &mut Context<Self>) {
        let Some(d) = &self.bench else { return };
        let Some(Ok(asked)) = d.rails.clone() else { return };
        let dir = quarter_kit::save::dir(d.path.parent());
        let name = format!("{}-rails.csv", d.path.file_stem().unwrap_or_default().to_string_lossy());
        let rx = cx.prompt_for_new_path(&dir, Some(&name));
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(f))) = rx.await {
                let f = quarter_kit::save::with_extension(f, "csv");
                quarter_kit::save::used(&f);
                this.update(cx, |s, cx| {
                    // The dialog has asked already whether a file that is there may be replaced.
                    match asked.write(&f, true) {
                        Ok(()) => s.say(format!("Saved {}.", f.display()), true, cx),
                        Err(e) => s.say(format!("{}.", e.trim_end_matches('.')), false, cx),
                    }
                })
                .ok();
            }
        })
        .detach();
    }

    /// The budget to read: what failed and what is not checked first, then each rail with what draws from it.
    fn rails_view(&self, d: &Bench, rails: &Result<voltage::rail_budget::Budget, String>, cx: &Context<Self>) -> Vec<AnyElement> {
        use voltage::rail_budget::Word;
        let t = &self.theme;
        let mut out = vec![small_title(t, "Rail budget").into_any_element()];
        let row = |id: &'static str, i: usize, l: String, ink: &str| div().id((id, i)).role(Role::ListItem).aria_label(SharedString::from(l.clone())).pt_1().text_size(px(quarter_kit::scale::LABEL)).text_color(c(ink)).child(l).into_any_element();
        let b = match rails {
            Ok(b) => b,
            Err(e) => {
                out.push(row("rails-none", 0, format!("No rail budget: {e}."), t.removed_ink));
                return out;
            }
        };
        out.push(row("rails-head", 0, format!("{}.", b.headline()), t.ink_2));
        out.extend(b.checks.iter().take(200).enumerate().map(|(i, k)| {
            let ink = match k.result { Word::Fail => t.removed_ink, Word::NotChecked => t.changed_ink, Word::Pass => t.added_ink };
            let limit = if k.limit.is_empty() { String::new() } else { format!("limit {}", k.limit) };
            let says = [k.value.as_str(), limit.as_str(), k.reason.as_str()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", ");
            row("rails-check", i, format!("{}: {}, {}. {says}", k.result.says(), k.of, k.what), ink)
        }));
        let mut n = 0;
        for r in b.rails.iter().take(60) {
            out.push(div().pt_2().font_weight(FontWeight::SEMIBOLD).child(format!("{}: {}", r.title(), r.load_text())).into_any_element());
            out.push(div().text_size(px(quarter_kit::scale::NOTE)).text_color(c(t.ink_3)).child(r.fed_by.clone()).into_any_element());
            for x in r.draws.iter().take(80) {
                n += 1;
                out.push(row("rails-draw", n, format!("{} {}: {}, {}", x.who, x.value, x.shown(), x.from), if x.amps.is_some() { t.ink_2 } else { t.changed_ink }));
            }
            if !r.not_counted.is_empty() {
                n += 1;
                out.push(row("rails-draw", n, format!("Not counted: {}", r.not_counted.join(", ")), t.ink_3));
            }
        }
        out.extend(b.notes.iter().enumerate().map(|(i, x)| row("rails-note", i, format!("Note: {x}."), t.ink_3)));
        out.push(div().pt_2().h(px(34.)).px_2().flex().items_center().rounded_md().bg(c(t.surface_hover)).child(d.entry.clone()).into_any_element());
        out.push(div().flex().flex_wrap().gap_2().py_2()
            .child(button(t, "rails-add", "Add line", Some("list-todo"), Kind::Quiet, cx.listener(|s, _, _, cx| s.add_to_rail_budget(cx))))
            .child(button(t, "rails-again", "Read again", Some("list-todo"), Kind::Quiet, cx.listener(|s, _, _, cx| s.rail_budget(cx))))
            .child(button(t, "rails-copy", "Copy as text", Some("copy"), Kind::Quiet, cx.listener(|s, _, _, cx| s.copy_rail_budget(cx))))
            .child(button(t, "rails-save", "Save as CSV", Some("download"), Kind::Quiet, cx.listener(|s, _, _, cx| s.save_rail_budget(cx))))
            .into_any_element());
        out
    }

    /// The BOM of the open schematic, with all the sheets below it. The file is only read. On the editing page it is the
    /// BOM of the drawing as it is now.
    pub fn make_bom(&mut self, cx: &mut Context<Self>) {
        if self.paper.is_some() {
            return self.paper_bom(cx);
        }
        let Some(path) = self.bench.as_ref().filter(|b| !b.board.board).map(|b| b.path.clone()) else { return };
        let (opened, from) = (self.opened, path.clone());
        let work = cx.background_spawn(async move { voltage::bom_out::file(&path) });
        cx.spawn(async move |this, cx| {
            let out = work.await;
            this.update(cx, |s, cx| {
                // Another file can be open by now, and this BOM is not about it.
                if let Some(b) = s.bench.as_mut().filter(|b| s.opened == opened && b.path == from) {
                    b.bom = Some(out);
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// The BOM that is shown, of the drawing that is open.
    fn made(&self) -> Option<&voltage::bom_out::Made> {
        let shown = match &self.paper {
            Some(p) => p.bom.as_ref(),
            None => self.bench.as_ref()?.bom.as_ref(),
        };
        shown?.as_ref().ok()
    }

    /// The BOM as text, split by tabs, so that a spreadsheet takes it as columns.
    pub fn copy_bom(&mut self, cx: &mut Context<Self>) {
        let Some(m) = self.made() else { return };
        let (text, lines, status, whole) = (m.text(), m.lines.len(), m.status().map_or(String::new(), |s| format!(" {s}.")), m.broken().is_none());
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
        self.say(format!("Copied the BOM as text: {lines} lines.{status} It pastes into a spreadsheet as columns."), whole, cx);
    }

    pub fn save_bom(&mut self, cx: &mut Context<Self>) {
        let (path, title) = match &self.paper {
            Some(p) => (p.path.clone(), p.title.clone()),
            None => match &self.bench {
                Some(b) => (Some(b.path.clone()), b.path.file_stem().unwrap_or_default().to_string_lossy().into_owned()),
                None => return,
            },
        };
        let Some(asked) = self.made().cloned() else { return };
        let dir = quarter_kit::save::dir(path.as_ref().and_then(|f| f.parent()));
        let name = format!("{title}-bom.csv");
        let rx = cx.prompt_for_new_path(&dir, Some(&name));
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(f))) = rx.await {
                let f = quarter_kit::save::with_extension(f, "csv");
                quarter_kit::save::used(&f);
                this.update(cx, |s, cx| if s.made() == Some(&asked) { s.keep_bom(&f, cx) } else { s.say("The BOM is not the one that you asked to save any more, so nothing was saved. Make it again, and save it then.", false, cx) }).ok();
            }
        })
        .detach();
    }

    /// Writes the BOM as CSV and reads it back. The dialog has asked already whether a file that is there may be replaced.
    pub fn keep_bom(&mut self, f: &Path, cx: &mut Context<Self>) {
        let Some(m) = self.made() else { return };
        let (said, good) = match m.write(f, true) {
            Ok(()) => (format!("Saved {}: {} lines, {} parts, read back as written. Voltage's BOM compare reads this file.", f.display(), m.lines.len(), m.parts()), true),
            Err(e) => (format!("{}.", e.trim_end_matches('.')), false),
        };
        self.say(said, good, cx);
    }

    /// The simulated circuit as a drawing of its own, for a run in time and everything else the simulator does.
    pub fn open_simulated(&mut self, cx: &mut Context<Self>) {
        let Some((title, sheet)) = self.bench.as_ref().and_then(|b| Some((b.path.file_stem()?.to_string_lossy().into_owned(), b.sim.as_ref()?.as_ref().ok()?.1.clone()))) else { return };
        self.show(sheet, title, None, cx);
    }

    pub fn board_page(&self, d: &Bench, cx: &Context<Self>) -> Div {
        let t = &self.theme;
        let b = &d.board;
        let fact = |name: &str, value: String| div().flex().flex_col().child(div().text_size(px(quarter_kit::scale::NOTE)).text_color(c(t.ink_3)).child(name.to_string())).child(div().text_size(px(quarter_kit::scale::TITLE)).font_weight(FontWeight::SEMIBOLD).child(value));
        let facts = div().flex().flex_none().flex_wrap().gap_x_7().gap_y_2().px_4().py_2p5()
            .children(b.size.map(|s| fact("Size", format!("{:.1} × {:.1} mm", s.0, s.1))))
            .when(b.board, |x| x.child(fact("Copper", format!("{} layers", b.copper))))
            .children(facts_of(b, &d.count).into_iter().map(|(name, n)| fact(&name, n)))
            .when(b.board, |x| x.child(fact("Holes", b.holes.to_string())))
            .children(b.thinnest.map(|w| fact("Min. track width", format!("{w:.2} mm"))))
            .child(div().flex_1())
            .when(b.board, |x| {
                let on = d.view.read(cx).flipped;
                x.child(button(t, "flip", if on { "Show front" } else { "Show back" }, Some("rotate-3d"), Kind::Quiet, cx.listener(|s, _, _, cx| {
                    if let Some(d) = &s.bench {
                        d.view.update(cx, |v, cx| {
                            v.flipped = !v.flipped;
                            v.again(cx);
                        });
                    }
                    cx.notify();
                })))
            });
        quarter_kit::dock::split(&t).flex_1().min_w_0().min_h_0()
            .child(self.board_left(d, cx))
            .child(quarter_kit::dock::region(t).flex().flex_col().flex_1().min_w_0().min_h_0().overflow_hidden().child(facts).child(div().flex_1().min_h_0().child(d.view.clone())).children(d.view.read(cx).pointer.map(|p| div().absolute().bottom_2().left_3().px_2().rounded_md().bg(c(t.surface).opacity(0.85)).font_family(t.font_mono).text_size(px(quarter_kit::scale::NOTE)).text_color(c(t.ink_3)).child(format!("{:.2}, {:.2} mm", p.0, p.1)))).children(d.edit.as_ref().map(|x| self.board_tools(x, cx))).relative())
            .child(self.board_right(d, cx))
    }

    fn board_left(&self, d: &Bench, cx: &Context<Self>) -> Div {
        let t = &self.theme;
        let view = d.view.read(cx);
        let used: std::collections::HashSet<u16> = d.board.plan.items.iter().map(|i| i.layer).collect();
        let dark = t.mode == quarter_shell::theme::Mode::Dark;
        let want = d.find.read(cx).text().trim().to_lowercase();
        let mut parts: Vec<(usize, &quarter_plan::Part)> = d.board.plan.parts.iter().enumerate().filter(|(_, p)| !p.name.is_empty() && (want.is_empty() || p.name.to_lowercase().contains(&want) || p.value.to_lowercase().contains(&want))).collect();
        parts.sort_by_key(|p| order(&p.1.name));
        let many = parts.len();
        quarter_kit::dock::region(t).flex().flex_col().flex_none().w(px(246.)).min_h_0()
            .when(d.board.board, |x| {
                x.child(div().px_3().pt_2().pb_1().child(small_title(t, "Layers"))).child(div().flex().flex_col().flex_none().px_1p5().children(view.plan.layers.iter().enumerate().rev().filter(|(n, l)| used.contains(&(*n as u16)) && !matches!(l.name.as_str(), "Holes" | "Words")).map(|(n, l)| {
                    let (on, ink) = (l.on, gpui::rgb(u32::from_be_bytes([0, l.ink[0], l.ink[1], l.ink[2]])));
                    let name = match l.name.as_str() { "F.Cu" => "Front copper", "B.Cu" => "Back copper", "F.SilkS" => "Front silkscreen", "B.SilkS" => "Back silkscreen", "Edge.Cuts" => "Board outline", "F.Mask" => "Front solder mask", "B.Mask" => "Back solder mask", "F.Paste" => "Front solder paste", "B.Paste" => "Back solder paste", "F.Fab" => "Front fabrication", "B.Fab" => "Back fabrication", "F.CrtYd" => "Front courtyard", "B.CrtYd" => "Back courtyard", n => n }.to_string();
                    quarter_kit::reach(t, div().id(("layer", n))).role(Role::CheckBox).aria_label(SharedString::from(name.clone())).aria_selected(on).flex().items_center().gap_2().h(px(25.)).px_1p5().rounded_md().cursor_pointer().hover(|h| h.bg(c(t.surface_hover)))
                        .child(div().size(px(12.)).rounded_full().bg(ink.opacity(0.25)).when(on, |d| d.bg(ink)).when(dark, |d| d.opacity(0.9)))
                        .child(div().flex_1().when(!on, |d| d.text_color(c(t.ink_3))).child(name))
                        .child(icon(if on { "eye" } else { "eye-off" }, 14., c(if on { t.ink_2 } else { t.ink_3 })))
                        .on_click(cx.listener(move |s, _, _, cx| {
                            if let Some(d) = &s.bench {
                                d.view.update(cx, |v, cx| v.layer(n, !on, cx));
                            }
                            cx.notify();
                        }))
                })))
            })
            .when(!d.board.sheets.is_empty(), |x| {
                x.child(div().px_3().pt_2().pb_1().child(small_title(t, "Sheets"))).child(div().flex().flex_col().flex_none().px_1p5().children(d.board.sheets.iter().enumerate().map(|(i, s)| {
                    let to = d.path.parent().map(|p| p.join(s)).unwrap_or_default();
                    quarter_kit::reach(t, div().id(("sheet", i))).role(Role::Button).aria_label(SharedString::from(s.clone())).flex().items_center().gap_2().h(px(26.)).px_1p5().rounded_md().cursor_pointer().hover(|h| h.bg(c(t.surface_hover))).child(icon("layers", 14., c(t.action))).child(div().flex_1().truncate().child(s.clone()))
                        .on_click(cx.listener(move |v, _, _, cx| v.open_board(&to, cx)))
                })))
            })
            .child(div().flex().items_center().justify_between().px_3().pt_2().pb_1().child(small_title(t, "Components")).child(div().text_size(px(quarter_kit::scale::NOTE)).text_color(c(t.ink_3)).child(many.to_string())))
            .child(div().px_2().pb_1p5().child(div().h(px(28.)).px_2().flex().items_center().rounded_md().bg(c(t.surface_hover)).child(d.find.clone())))
            .child(div().id("board-parts").flex().flex_col().flex_1().min_h_0().overflow_y_scroll().follows_focus().px_1p5().pb_2().children(parts.into_iter().take(400).map(|(n, p)| {
                let on = view.lit.1 == n as u32 + 1;
                quarter_kit::reach(t, div().id(("bp", n))).role(Role::ListItem).aria_label(SharedString::from(p.name.clone())).aria_selected(on).flex().flex_none().items_center().gap_2().h(px(25.)).px_1p5().rounded_md().cursor_pointer().when(on, |d| d.bg(c(t.surface_selected)).font_weight(FontWeight::MEDIUM)).when(!on, |d| d.hover(|h| h.bg(c(t.surface_hover))))
                    .child(div().flex_none().w(px(52.)).truncate().child(p.name.clone())).child(div().flex_1().min_w_0().truncate().text_size(px(quarter_kit::scale::LABEL)).text_color(c(t.ink_3)).child(p.value.clone())).when(p.back, |d| d.child(div().text_size(px(quarter_kit::scale::NOTE)).text_color(c(t.ink_3)).child("back")))
                    .on_click(cx.listener(move |s, _, _, cx| {
                        if let Some(d) = &s.bench {
                            d.view.update(cx, |v, cx| v.light(0, n as u32 + 1, cx));
                        }
                        cx.notify();
                    }))
            })).when(many > 400, |x| x.child(div().p_2().text_size(px(quarter_kit::scale::LABEL)).text_color(c(t.ink_3)).child("Showing the first 400. Type to find the others."))))
    }

    /// The verdict of the Board check: the worst first, each check with its word, and the parts or nets that it names.
    fn check_view(&self, r: &voltage::board_check::Report) -> AnyElement {
        let t = &self.theme;
        div().id("board-check").flex().flex_col().gap_1().pb_2()
            .child(small_title(t, "Board check"))
            .child(div().text_size(px(quarter_kit::scale::LABEL)).text_color(c(t.ink_2)).child(r.headline()))
            .children(r.sorted().into_iter().enumerate().map(|(i, k)| {
                let ink = match k.word() { "FAIL" => t.removed_ink, "Not checked" => t.changed_ink, _ => t.added_ink };
                let says = k.says();
                div().id(("check", i)).role(Role::ListItem).aria_label(SharedString::from(format!("{}: {}", k.name, k.word()))).flex().flex_col().py(px(2.))
                    .child(div().flex().gap_2().child(div().flex_none().w(px(84.)).font_weight(FontWeight::SEMIBOLD).text_color(c(ink)).child(k.word())).child(div().flex_1().min_w_0().child(k.name)))
                    .when(!says.is_empty(), |x| x.child(div().pl(px(92.)).text_size(px(quarter_kit::scale::LABEL)).text_color(c(t.ink_3)).child(says)))
            }))
            .into_any_element()
    }

    fn board_right(&self, d: &Bench, cx: &Context<Self>) -> Div {
        let t = &self.theme;
        let view = d.view.read(cx);
        let plan = &d.board.plan;
        let item = view.picked.and_then(|i| plan.items.get(i));
        let part = item.map_or(view.lit.1, |i| i.part);
        let net = item.map_or(view.lit.0, |i| i.net);
        let pair = |a: &str, b: String| div().flex().gap_2().py(px(2.)).child(div().flex_none().w(px(92.)).text_color(c(t.ink_3)).child(a.to_string())).child(div().flex_1().min_w_0().child(b));
        let mut out: Vec<AnyElement> = d.edit.as_ref().map_or(vec![], |x| self.layout_side(x, cx));
        if let Some(r) = &d.check {
            out.push(self.check_view(r));
        }
        if let Some(rails) = &d.rails {
            out.extend(self.rails_view(d, rails, cx));
        }
        if let Some(sim) = &d.sim {
            out.push(small_title(t, "Simulated at rest").into_any_element());
            let lines = match sim { Ok(s) => s.0.clone(), Err(e) => vec![format!("Not simulated: {e}.")] };
            out.extend(lines.into_iter().take(300).enumerate().map(|(i, l)| div().id(("sim", i)).role(Role::ListItem).aria_label(SharedString::from(l.clone())).py(px(1.)).child(l).into_any_element()));
            if sim.is_ok() {
                out.push(div().py_2().child(button(t, "sim-open", "Open as a circuit", Some("wire"), Kind::Quiet, cx.listener(|s, _, _, cx| s.open_simulated(cx)))).into_any_element());
            }
        }
        if let Some(bom) = &d.bom {
            out.extend(self.bom_view(bom, cx));
        }
        if let Some(p) = (part as usize).checked_sub(1).and_then(|i| plan.parts.get(i)) {
            out.push(div().text_size(px(quarter_kit::scale::TITLE)).font_weight(FontWeight::SEMIBOLD).child(p.name.clone()).into_any_element());
            out.push(pair("Value", p.value.clone()).into_any_element());
            if !p.form.is_empty() {
                out.push(pair("Footprint", p.form.clone()).into_any_element());
            }
            if d.board.board {
                out.push(pair("Position", format!("{:.2}, {:.2} mm, {}", p.at.0, p.at.1, if p.back { "on the back" } else { "on the front" })).into_any_element());
            }
            let mut on: Vec<(u32, String)> = plan.items.iter().filter(|i| i.part == part && i.net != 0).map(|i| (i.net, plan.nets[i.net as usize].clone())).collect();
            on.sort_by(|a, b| a.1.cmp(&b.1));
            on.dedup();
            if !on.is_empty() {
                out.push(div().pt_2().child(small_title(t, "Nets")).into_any_element());
                out.extend(on.into_iter().take(80).map(|(n, name)| quarter_kit::reach(t, div().id(("pn", n as usize))).role(Role::Button).aria_label(SharedString::from(name.clone())).px_1p5().py(px(2.)).rounded_md().cursor_pointer().hover(|h| h.bg(c(t.surface_hover))).text_color(c(t.action_soft_ink)).child(name).on_click(cx.listener(move |s, _, _, cx| {
                    if let Some(d) = &s.bench {
                        d.view.update(cx, |v, cx| v.light(n, 0, cx));
                    }
                    cx.notify();
                })).into_any_element()));
            }
        }
        if net != 0 && (part == 0 || item.is_some()) {
            let (who, long) = &d.nets[net as usize];
            out.push(div().pt_2().text_size(px(if part == 0 { 17. } else { 14. })).font_weight(FontWeight::SEMIBOLD).child(plan.nets[net as usize].clone()).into_any_element());
            if let Some(quarter_plan::Shape::Line { wide, .. }) = item.map(|i| &i.shape) {
                out.push(pair("Track", format!("{wide:.2} mm wide, {}", plan.layers[item.map_or(0, |i| i.layer as usize)].name)).into_any_element());
            }
            if *long > 0. {
                out.push(pair("Net length", format!("{long:.1} mm")).into_any_element());
            }
            if !who.is_empty() {
                out.push(div().pt_2().child(small_title(t, format!("Components on this net: {}", who.len()))).into_any_element());
                out.push(div().flex().flex_wrap().gap_1().children(who.iter().take(120).map(|w| {
                    let n = plan.parts.iter().position(|p| p.name == *w).unwrap_or(0);
                    quarter_kit::reach(t, div().id(("np", n))).role(Role::Button).aria_label(SharedString::from(w.clone())).px_1p5().rounded_md().bg(c(t.surface_sunken)).cursor_pointer().hover(|h| h.bg(c(t.surface_selected))).child(w.clone()).on_click(cx.listener(move |s, _, _, cx| {
                        if let Some(d) = &s.bench {
                            d.view.update(cx, |v, cx| v.light(0, n as u32 + 1, cx));
                        }
                        cx.notify();
                    }))
                })).into_any_element());
            }
        }
        if out.is_empty() {
            out.push(div().text_color(c(t.ink_3)).line_height(relative(1.45)).child(if d.board.board { "Click a track or a pad to see its net and the components on it. Click a component in the list to zoom to it." } else { "Click a component in the schematic or in the list to see its value and footprint." }).into_any_element());
        }
        quarter_kit::dock::region(t).flex().flex_col().flex_none().w(px(290.)).min_h_0()
            .child(div().id("board-right").flex().flex_col().flex_1().min_h_0().overflow_y_scroll().follows_focus().p_3().gap_1().children(out))
            .when(!plan.left_out.is_empty(), |x| x.child(div().flex_none().p_3().child(small_title(t, "Not shown")).children(plan.left_out.iter().map(|l| div().pt_1().text_size(px(quarter_kit::scale::LABEL)).text_color(c(t.ink_2)).child(l.clone())))))
            .child(div().flex_none().p_3().text_size(px(quarter_kit::scale::LABEL)).text_color(c(t.ink_3)).line_height(relative(1.45)).children(d.count.as_ref().err().filter(|_| !d.board.board).map(|e| div().pb_2().child(format!("Number of nets: not available. {e}.")))).child(d.why.clone())
                .when(!d.board.board, |x| x.child(div().pt_2().child(button(t, "board-simulate", "Simulate", Some("wire"), Kind::Quiet, cx.listener(|s, _, _, cx| s.simulate_board(cx))))))
                .when(!d.board.board, |x| x.child(div().pt_2().child(self.bom_button(cx))))
                .when(!d.board.board, |x| x.child(div().pt_2().child(button(t, "board-rails", "Rail budget", Some("list-todo"), Kind::Quiet, cx.listener(|s, _, _, cx| s.rail_budget(cx))))))
                .when(!d.board.board, |x| x.child(div().pt_2().child(button(t, "draw-copy", "Edit a copy", Some("wire"), Kind::Quiet, cx.listener(|s, _, _, cx| s.draw_on_copy(cx)))))))
    }
}

impl Volt {
    pub(crate) fn bom_button(&self, cx: &Context<Self>) -> impl IntoElement {
        button(&self.theme, "board-bom", "Make BOM", Some("list-todo"), Kind::Quiet, cx.listener(|s, _, _, cx| s.make_bom(cx)))
    }

    /// The BOM of the drawing that is open, to read: whether it can be taken as whole, what is wrong or not checked, then
    /// the lines, what was left out, and the buttons.
    pub(crate) fn bom_view(&self, bom: &Result<voltage::bom_out::Made, String>, cx: &Context<Self>) -> Vec<AnyElement> {
        let t = &self.theme;
        let mut out = vec![small_title(t, "BOM").into_any_element()];
        let m = match bom {
            Ok(m) => m,
            Err(e) => {
                out.push(div().id("bom-none").role(Role::ListItem).aria_label(SharedString::from(format!("No BOM: {e}."))).child(format!("No BOM: {e}.")).into_any_element());
                return out;
            }
        };
        let row = |id: &'static str, i: usize, l: String, ink: &str| div().id((id, i)).role(Role::ListItem).aria_label(SharedString::from(l.clone())).pt_1().text_size(px(quarter_kit::scale::LABEL)).text_color(c(ink)).child(l).into_any_element();
        // A list that is cut says so.
        let cut = |mut v: Vec<String>, most: usize| {
            if v.len() > most {
                let more = v.len() - most;
                v.truncate(most);
                v.push(format!("And {more} more. Copy as text has them all."));
            }
            v
        };
        out.push(div().text_size(px(quarter_kit::scale::LABEL)).text_color(c(t.ink_2)).child(m.headline()).into_any_element());
        if let Some(s) = m.status() {
            out.push(row("bom-status", 0, format!("{s}."), if m.broken().is_some() { t.removed_ink } else { t.changed_ink }));
        }
        // Before the lines, which can be many.
        let flags: Vec<String> = m.wrong.iter().map(|w| format!("FAIL, two parts with one reference: {w}.")).chain(m.not_checked.iter().map(|n| format!("Not checked: {n}."))).collect();
        out.extend(cut(flags, 200).into_iter().enumerate().map(|(i, l)| row("bom-flag", i, l, t.ink_2)));
        out.extend(m.lines.iter().take(300).enumerate().map(|(i, l)| {
            let lcsc = if l.lcsc.is_empty() { String::new() } else { format!("LCSC {}", l.lcsc) };
            let what = [&l.value, &l.footprint, &l.manufacturer, &l.part_number, &lcsc, &l.other_numbers, &l.rated_voltage].into_iter().filter(|s| !s.is_empty()).map(String::as_str).collect::<Vec<_>>().join(" ");
            let label = format!("{} × {what}: {}", l.quantity(), l.references.join(", "));
            div().id(("bom", i)).role(Role::ListItem).aria_label(SharedString::from(label.clone())).py(px(1.)).child(label).into_any_element()
        }));
        if m.lines.len() > 300 {
            out.push(div().text_size(px(quarter_kit::scale::LABEL)).text_color(c(t.ink_3)).child(format!("Showing the first 300 lines of {}. Copy as text or Save as CSV has them all.", m.lines.len())).into_any_element());
        }
        let said: Vec<String> = m.left_out().into_iter().map(|l| format!("Left out: {l}.")).chain(m.notes.iter().map(|n| format!("Note: {n}."))).collect();
        out.extend(cut(said, 80).into_iter().enumerate().map(|(i, l)| row("bom-note", i, l, t.ink_3)));
        out.push(div().flex().flex_wrap().gap_2().py_2()
            .child(button(t, "bom-copy", "Copy as text", Some("copy"), Kind::Quiet, cx.listener(|s, _, _, cx| s.copy_bom(cx))))
            .child(button(t, "bom-save", "Save as CSV", Some("download"), Kind::Quiet, cx.listener(|s, _, _, cx| s.save_bom(cx))))
            .into_any_element());
        out
    }
}

/// The numbers above the view. What cannot be counted has no number.
fn facts_of(b: &Board, count: &Result<plan::Count, String>) -> Vec<(String, String)> {
    let name = |what: &str, sheets: usize| if sheets > 1 { format!("{what}, {sheets} sheets") } else { what.to_string() };
    if b.board {
        return vec![("Components".into(), b.plan.parts.iter().filter(|p| !p.name.is_empty()).count().to_string()), ("Nets".into(), (b.plan.nets.len() - 1).to_string())];
    }
    match count {
        Ok(c) => vec![(name("Components", c.sheets), if c.off_board == 0 { c.components.to_string() } else { format!("{} ({} not on the board)", c.components, c.off_board) }), (name("Nets", c.sheets), c.nets.to_string())],
        // The units of one chip are one component.
        Err(_) => {
            let (open, named): (Vec<&str>, Vec<&str>) = b.plan.parts.iter().map(|p| p.name.as_str()).filter(|n| !n.is_empty()).partition(|n| n.ends_with('?'));
            vec![("Components on this sheet".into(), (open.len() + named.into_iter().collect::<std::collections::BTreeSet<_>>().len()).to_string())]
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{facts_of, plan};

    #[test]
    fn a_schematic_has_its_numbers_or_none() {
        let mut d = quarter_board::Doc::new();
        for l in include_str!("../../../crates/board/tests/first_board.txt").lines().filter(|l| !l.starts_with("//")) {
            d.say(l).unwrap();
        }
        let b = plan::read(d.text()).unwrap();
        let say = |f: Vec<(String, String)>| f.into_iter().map(|(a, b)| format!("{a} {b}")).collect::<Vec<_>>();
        assert_eq!(say(facts_of(&b, &plan::count(d.text(), &|_| None))), ["Components 7", "Nets 4"]);
        assert_eq!(say(facts_of(&b, &Err("buses".into()))), ["Components on this sheet 7"]);
    }
}

#[cfg(test)]
mod window_tests {
    use super::*;

    /// What the window draws of the Board check, from its accessibility tree: the rows "Name: WORD", in the order of the page.
    fn drawn(cx: &mut gpui::VisualTestContext) -> Vec<String> {
        cx.simulate_accessibility_activation();
        cx.run_until_parked();
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
        let json = cx.update(|w, _| w.debug_a11y_tree_json()).expect("an accessibility tree");
        let v: serde_json::Value = serde_json::from_str(&json).unwrap();
        let mut rows: Vec<(usize, String)> = v["nodes"].as_object().expect("nodes").values().filter(|n| n["aria"]["role"] == "ListItem").filter_map(|n| {
            let id = n["element_id"].as_str()?;
            let number: usize = id.strip_prefix("NamedInteger(\"check\", ")?.trim_end_matches(')').parse().ok()?;
            Some((number, n["aria"]["label"].as_str()?.to_string()))
        }).collect();
        rows.sort();
        assert!(!rows.is_empty(), "no row of the check in the tree: {:?}", v["nodes"].as_object().unwrap().values().map(|n| format!("{} {} {}", n["aria"]["role"], n["element_id"], n["aria"]["label"])).collect::<Vec<_>>());
        rows.into_iter().map(|r| r.1).collect()
    }

    /// The labels of all rows with this name in the window, in their order.
    fn labels(cx: &mut gpui::VisualTestContext, name: &str) -> Vec<String> {
        cx.simulate_accessibility_activation();
        cx.run_until_parked();
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
        let json = cx.update(|w, _| w.debug_a11y_tree_json()).expect("an accessibility tree");
        let v: serde_json::Value = serde_json::from_str(&json).unwrap();
        let mut rows: Vec<(usize, String)> = v["nodes"].as_object().expect("nodes").values().filter_map(|n| {
            let id = n["element_id"].as_str()?;
            Some((id.strip_prefix(&format!("NamedInteger(\"{name}\", "))?.trim_end_matches(')').parse().ok()?, n["aria"]["label"].as_str()?.to_string()))
        }).collect();
        rows.sort();
        rows.into_iter().map(|r| r.1).collect()
    }

    /// Row 48 in the window: a .kicad_sch of somebody else is opened, Simulate is pressed, and the voltages are read; then it
    /// is opened as a circuit. By hand: 5 V over 10k and 22k is 5 * 22 / 32 = 3.4375 V at FB. The net REG hangs on the output
    /// of a regulator without a model: it has no voltage, and the reason names the pin.
    #[gpui::test(iterations = 10)]
    fn a_kicad_schematic_is_simulated_in_the_window(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("voltage-ui-simulate-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("board.kicad_sch");
        std::fs::write(&file, include_str!("../../voltage/tests/data/simulate/board.kicad_sch")).unwrap();
        cx.update(|cx| quarter_kit::settings::init("Voltage", &[], cx));
        let (v, cx) = cx.add_window_view(|window, cx| Volt::new(None, window, cx));
        v.update_in(cx, |v, _, cx| v.open(&file, cx));
        cx.run_until_parked();
        assert!(v.read_with(cx, |v, _| v.bench.is_some()), "it is not the person's own, so it opens to be read");
        assert!(labels(cx, "sim").is_empty());
        v.update_in(cx, |v, _, cx| v.simulate_board(cx));
        cx.run_until_parked();
        let said = labels(cx, "sim");
        assert!(said.iter().any(|l| l.starts_with("FB ") && l.ends_with(" 3.4375 V")), "{said:#?}");
        assert!(!said.iter().any(|l| l.starts_with("REG ")), "a net behind a chip without a model has no number: {said:#?}");
        assert!(said.iter().any(|l| l.contains("net REG") && l.contains("U1")), "{said:#?}");
        assert!(said.iter().any(|l| l.starts_with("Not included, no simulation model: U1")), "{said:#?}");
        // The voltages stand on the schematic too: a number at FB, and words at REG, which has none.
        let written = v.read_with(cx, |v, cx| v.bench.as_ref().map(|b| b.view.read(cx).plan.items.iter().filter_map(|i| if let quarter_plan::Shape::Text { text, .. } = &i.shape { Some(text.clone()) } else { None }).collect::<Vec<_>>()).unwrap_or_default());
        assert!(written.iter().any(|t| t.starts_with("3.4") && t.ends_with(" V")), "{written:?}");
        assert!(written.iter().any(|t| t == "not calculated"), "{written:?}");
        v.update_in(cx, |v, _, cx| v.open_simulated(cx));
        cx.run_until_parked();
        let (gone, texts) = v.read_with(cx, |v, _| (v.bench.is_none(), v.desk.sheet.items.iter().filter_map(|i| if let quarter_schematic::Item::Text { text, .. } = i { Some(text.clone()) } else { None }).collect::<Vec<_>>()));
        assert!(gone && texts.iter().any(|t| t.contains("net REG")), "{texts:#?}");
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Row 66 in the window: a person opens the real Glasgow project (its folder), presses Make BOM, reads the lines, copies
    /// them as text and saves them as CSV. Driven: the calls that the buttons make, and the read in the background. Not
    /// driven: the file dialog, and pixels.
    #[gpui::test]
    fn the_bom_of_the_real_project_is_made_copied_and_saved_in_the_window(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| quarter_kit::settings::init("Voltage", &[], cx));
        let (v, cx) = cx.add_window_view(|window, cx| Volt::new(None, window, cx));
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../voltage/tests/data/real-kicad/glasgow-revC3");
        v.update_in(cx, |v, _, cx| v.open(&dir, cx));
        cx.run_until_parked();
        assert!(labels(cx, "bom").is_empty(), "no BOM before it is asked for");
        v.update_in(cx, |v, _, cx| v.make_bom(cx));
        cx.run_until_parked();
        let made = v.read_with(cx, |v, _| v.bench.as_ref().and_then(|b| b.bom.clone()));
        let made = made.expect("a BOM").expect("the BOM is made");
        assert_eq!((made.parts(), made.lines.len()), (245, 66));
        let rows = labels(cx, "bom");
        println!("{} lines drawn, the first: {:?}", rows.len(), rows.first());
        assert!(rows.len() >= 10, "{rows:#?}");
        assert!(rows.iter().any(|r| r.starts_with("73 × u1 Capacitor_SMD:C_0402_1005Metric Taiyo Yuden TMK105BJ104KV-F: ")), "{rows:#?}");
        let notes = labels(cx, "bom-note");
        assert!(notes.iter().any(|n| n.starts_with("Left out: 12 parts marked do not fit (DNP): ")), "{notes:#?}");
        assert!(notes.iter().any(|n| n.starts_with("Left out: 211 power symbols")), "{notes:#?}");
        v.update_in(cx, |v, _, cx| v.copy_bom(cx));
        let copied = cx.update(|_, cx| cx.read_from_clipboard()).and_then(|c| c.text()).unwrap_or_default();
        assert!(copied.starts_with("glasgow.kicad_sch: 245 parts on 66 lines, from 474 symbols on 4 sheets.\nQty\tReferences\tValue\tFootprint\tManufacturer\tMPN\n"), "{copied}");
        assert_eq!(copied, made.text());
        let f = std::env::temp_dir().join(format!("voltage-ui-bom-{}.csv", std::process::id()));
        v.update_in(cx, |v, _, cx| v.keep_bom(&f, cx));
        let back = voltage::bom::read(&voltage::csv::read_text(&std::fs::read_to_string(&f).expect("saved"))).unwrap();
        assert_eq!(back.lines.iter().map(|l| l.quantity).sum::<f64>(), 245.0);
        std::fs::remove_file(&f).ok();
    }

    /// A BOM that misses parts says so at its top, and so does the message after Copy as text.
    #[gpui::test]
    fn the_window_says_first_that_a_bom_is_not_whole(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("voltage-ui-bom-gone-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("top.kicad_sch");
        std::fs::write(&file, "(kicad_sch (version 20231120) (uuid \"r\") (symbol (lib_id \"Device:R\") (at 10 10 0) (uuid \"a\") (property \"Reference\" \"R1\" (at 0 0 0)) (property \"Value\" \"1k\" (at 0 0 0)) (property \"Footprint\" \"R_0402\" (at 0 0 0))) (sheet (at 50 50) (size 20 20) (uuid \"b\") (property \"Sheetname\" \"Gone\" (at 0 0 0)) (property \"Sheetfile\" \"gone.kicad_sch\" (at 0 0 0))))").unwrap();
        cx.update(|cx| quarter_kit::settings::init("Voltage", &[], cx));
        let (v, cx) = cx.add_window_view(|window, cx| Volt::new(None, window, cx));
        v.update_in(cx, |v, _, cx| v.open(&file, cx));
        cx.run_until_parked();
        v.update_in(cx, |v, _, cx| v.make_bom(cx));
        cx.run_until_parked();
        let status = labels(cx, "bom-status");
        assert_eq!(status, ["Not whole: a sheet was not read."]);
        let flags = labels(cx, "bom-flag");
        assert!(flags.iter().any(|f| f.starts_with("Not checked: The sheet /Gone/")), "{flags:#?}");
        v.update_in(cx, |v, _, cx| v.copy_bom(cx));
        let said = v.read_with(cx, |v, _| v.notice.clone()).unwrap_or_default();
        assert!(said.0.contains("Not whole") && !said.1, "{said:?}");
        std::fs::remove_dir_all(&dir).ok();
    }

    /// A KiCad file that cannot be read, asked for while a run was under way, left the window at "Running…" for good.
    #[gpui::test]
    fn a_board_that_fails_to_open_lets_the_run_finish(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("voltage-ui-bad-board-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("bad.kicad_pcb");
        std::fs::write(&file, "not a board").unwrap();
        cx.update(|cx| quarter_kit::settings::init("Voltage", &[], cx));
        let (v, cx) = cx.add_window_view(|window, cx| Volt::new(None, window, cx));
        v.update(cx, |v, cx| {
            v.open_sample(voltage::samples::SAMPLES.iter().find(|s| s.id == "divider").unwrap(), cx);
            v.open(&file, cx);
        });
        cx.executor().advance_clock(std::time::Duration::from_secs(5));
        cx.run_until_parked();
        let (working, plots, said) = v.read_with(cx, |v, _| (v.working, v.answer.plots.len(), v.notice.clone().unwrap_or_default()));
        assert!(said.0.contains("Could not open"), "{said:?}");
        assert!(!working && plots > 0, "the run of the drawing never came in: working {working}, plots {plots}");
        std::fs::remove_dir_all(&dir).ok();
    }

    /// A person opens the real Glasgow project (its folder) and the window says the verdict of each check, the worst first.
    /// Driven: `open` as the Open command calls it, and the read in the background. Not driven: the file dialog, and pixels.
    #[gpui::test]
    fn opening_the_real_project_shows_the_board_check(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| quarter_kit::settings::init("Voltage", &[], cx));
        let (v, cx) = cx.add_window_view(|window, cx| Volt::new(None, window, cx));
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../voltage/tests/data/real-kicad/glasgow-revC3");
        v.update_in(cx, |v, _, cx| v.open(&dir, cx));
        cx.run_until_parked();
        let held = v.read_with(cx, |v, _| v.bench.as_ref().and_then(|b| b.check.as_ref()).map(|r| r.headline()));
        assert_eq!(held.as_deref(), Some("glasgow: 4 passed, 0 failed, 1 not checked"));
        let rows = drawn(cx);
        assert_eq!(rows, [
            "Power rails of limits.txt: Not checked",
            "Duplicate references: PASS",
            "Value and footprint: PASS",
            "Single-pad nets: PASS",
            "Schematic parts on the board: PASS",
        ].map(String::from), "{rows:#?}");
    }
}
