//! The page where a schematic of a board is drawn. The pointer and the keys only send the commands of
//! `quarter_board::draw`, the same that an agent sends on the command line. What hangs at the pointer is the drawing as
//! it would be after the press, so nothing is shown that the press does not do.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use gpui::{
    AnyElement, App, Bounds, Context, CursorStyle, Div, Entity, FontWeight, Hsla, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PathBuilder, Pixels, Point as P, Role, ScrollDelta, ScrollEvent, SharedString, TextAlign, Window, canvas, div, fill, point, prelude::*, px, relative, size,
};
use quarter_board::doc::WHY;
use quarter_board::check::{Finding, REST, check, headline, scope};
use quarter_board::draw::{Go, Spot, few};
use quarter_board::look::{Kind as What, Thing, catch, snap, things, under};
use quarter_board::parts::{FLAG, PARTS, SIGNS, search};
use quarter_board::library::{self, Found};
use quarter_board::{At, Command, Doc, Known, mine};
use quarter_kit::FollowsFocus;
use quarter_kit::chart::si;
use quarter_kit::drafts::{said, unfiled};
use quarter_kit::input::{Input, InputEvent};
use quarter_kit::{Kind, button, c, control, icon, icon_button, key_text, small_title};
use quarter_plan::{Plan, Shape, Side};
use quarter_shell::theme::{Mode, Theme};
use voltage::foot;
use voltage::plan::{aside, whole};
use voltage::rest::{Rest, rest};

use crate::sheet::words;
use crate::state::{ANOTHER, Volt};

/// Steps of the file in a millimetre.
const MM: f32 = 10_000.;

#[derive(Debug, Clone, PartialEq)]
enum Tool {
    Pick,
    /// The places where the wire was pressed so far.
    Wire(Vec<At>),
    Part(String),
    Power(String),
    NoConnect,
}

enum Drag {
    Pan(P<Pixels>, (f32, f32)),
    /// What is picked, from where, and how far it went so far.
    Move(At, At),
    Box(At, At),
}

/// A box that is open on the sheet: a value that is changed, or the name of a new label.
struct Open {
    at: At,
    /// The thing that is changed. Nothing for a new label.
    id: Option<String>,
    input: Entity<Input>,
}

pub struct Paper {
    pub doc: Doc,
    pub path: Option<PathBuf>,
    pub title: String,
    /// The drawing after what the pointer is about to do.
    trial: Option<Arc<Plan>>,
    plan: Arc<Plan>,
    things: Vec<Thing>,
    found: Vec<Finding>,
    /// What was checked, and what was not.
    scope: (Vec<&'static str>, Vec<String>),
    rest: Option<Rest>,
    /// Where the voltages stand, for capitals of this height. Worked out again when the drawing or they change.
    aside: Option<(f32, Vec<Option<((f32, f32), (f32, f32))>>)>,
    stop: Arc<AtomicBool>,
    ticket: u64,
    tool: Tool,
    turn: u8,
    flip: char,
    picked: BTreeSet<String>,
    drag: Option<Drag>,
    pointer: At,
    /// Pixels in a millimetre, and the place of the sheet's corner in the panel.
    zoom: f32,
    pan: (f32, f32),
    area: Option<Bounds<Pixels>>,
    fit: bool,
    find: Entity<Input>,
    open: Option<Open>,
    /// Name, value and footprint of the part that is picked.
    boxes: Vec<(&'static str, Entity<Input>)>,
    /// The footprint of the part that is picked, held against the library of this computer and the pins of its symbol.
    land: Option<(quarter_report::Answer, String)>,
    /// What the last command said.
    said: Option<String>,
    /// The last command, to change its values after it was done.
    last: Entity<Input>,
    pictures: Vec<(&'static str, Arc<Plan>)>,
    /// The symbols of the KiCad on this computer, once they are read.
    library: Arc<Vec<Found>>,
    /// The search for a command, while it is open.
    seek: Option<Entity<Input>>,
    /// The file, to see when KiCad saves it.
    pub watch: quarter_kit::disk::Watch,
    /// The drawing came back from an older file than the one on disk: the next save says so first.
    pub behind: bool,
    /// The BOM of the drawing as it is, once it is asked for. Or why there is none.
    pub bom: Option<Result<voltage::bom_out::Made, String>>,
}

impl Paper {
    pub fn dress(&self, t: &Theme, cx: &mut Context<Volt>) {
        for i in self.boxes.iter().map(|b| &b.1).chain(self.open.iter().map(|o| &o.input)).chain([&self.find, &self.last]).chain(&self.seek) {
            i.update(cx, |i, _| i.theme = t.clone());
        }
    }

    pub fn put_away(&mut self) {
        (self.open, self.seek) = (None, None);
    }

    fn origin(&self) -> Option<P<Pixels>> {
        Some(self.area?.origin + point(px(self.pan.0), px(self.pan.1)))
    }

    fn on_screen(&self, p: At) -> P<Pixels> {
        let o = self.origin().unwrap_or_default();
        point(o.x + px(p.0 as f32 / MM * self.zoom), o.y + px(p.1 as f32 / MM * self.zoom))
    }

    fn on_sheet(&self, p: P<Pixels>) -> At {
        let o = self.origin().unwrap_or_default();
        ((f32::from(p.x - o.x) / self.zoom * MM) as i64, (f32::from(p.y - o.y) / self.zoom * MM) as i64)
    }

    /// As far as a press may miss, in steps of the file.
    fn reach(&self, pixels: f32) -> i64 {
        (pixels / self.zoom * MM) as i64
    }

    /// Things are called by their names on the board where they have one of their own, so that the steps can be read.
    fn called(&self, id: &str) -> String {
        let own = self.things.iter().find(|t| t.id == id).filter(|t| matches!(t.kind, What::Part | What::Sign) && !t.name.is_empty() && !t.name.ends_with('?'));
        own.filter(|t| self.things.iter().filter(|o| o.name == t.name).count() == 1).map_or_else(|| id.to_string(), |t| t.name.clone())
    }

    /// The command that a press would send now.
    fn next(&self) -> Option<Command> {
        let at = |p| Spot::At(snap(p));
        let caught = || Spot::At(catch(&self.things, self.pointer, self.reach(14.)).0);
        match &self.tool {
            Tool::Part(part) => Some(Command::Place { part: part.clone(), at: at(self.pointer), turn: self.turn, flip: self.flip, value: None, name: None, footprint: None, unit: 1 }),
            Tool::Power(name) => Some(Command::Power { name: name.clone(), at: caught(), turn: self.turn }),
            Tool::NoConnect => Some(Command::NoConnect(caught())),
            Tool::Wire(p) if !p.is_empty() => Some(Command::Wire(p.iter().copied().map(Spot::At).chain([caught()]).collect())),
            _ => match self.drag {
                Some(Drag::Move(_, by)) if by != (0, 0) => Some(Command::Move { what: self.picked.iter().map(|i| self.called(i)).collect(), go: Go::By(by), anyway: false }),
                _ => None,
            },
        }
    }

    fn look_ahead(&mut self) {
        self.trial = self.next().and_then(|c| self.doc.trial(&c).ok()).and_then(|d| plan(&d));
    }

    /// All of the drawing in millimetres, its texts too.
    fn room(&self) -> Option<((f32, f32), (f32, f32))> {
        whole(&self.plan, true)
    }

    /// One sentence for the next step, and the keys behind it.
    fn hint(&self, key: &dyn Fn(&str) -> String) -> (String, String) {
        let turn = format!("{} rotates, {} mirrors, Esc cancels", key("edit.turn"), key("edit.flip"));
        let (a, b) = match &self.tool {
            Tool::Part(_) => ("part", turn),
            Tool::Power(_) => ("power", turn),
            Tool::NoConnect => ("no-connect", "Esc ends".into()),
            Tool::Wire(p) if p.is_empty() => ("wire 0", "Esc ends".into()),
            Tool::Wire(_) => ("wire 1", "Esc cancels this wire".into()),
            Tool::Pick if matches!(self.drag, Some(Drag::Move(..))) => ("drag", String::new()),
            Tool::Pick if !self.picked.is_empty() => ("selected", format!("{} rotates, {} mirrors, {} deletes, {} draws a wire", key("edit.turn"), key("edit.flip"), key("edit.delete"), key("tool.wire"))),
            Tool::Pick if self.things.is_empty() => ("empty", "Type to search".into()),
            Tool::Pick if self.found.is_empty() => ("good", format!("{} saves", key("file.save"))),
            Tool::Pick => ("wrong", format!("{} draws a wire, {} places a power symbol, {} places a no-connect flag", key("tool.wire"), key("tool.power"), key("tool.no-connect"))),
        };
        (foot::hint(a).into(), b)
    }
}

fn plan(d: &Doc) -> Option<Arc<Plan>> {
    voltage::plan::read(d.text()).ok().map(|b| Arc::new(b.plan))
}

/// Every symbol of the list, drawn once.
fn pictures() -> Vec<(&'static str, Arc<Plan>)> {
    let one = |line: String| {
        let mut d = Doc::new();
        d.say(&line).ok()?;
        voltage::plan::read(d.text()).ok().map(|mut b| {
            b.plan.items.retain(|i| !matches!(i.shape, Shape::Text { .. }));
            b.plan.room = whole(&b.plan, false).unwrap_or(b.plan.room);
            Arc::new(b.plan)
        })
    };
    PARTS.iter().filter_map(|p| Some((p.name, one(format!("place {} at 0,0", p.name))?))).chain(SIGNS.iter().chain([&FLAG]).filter_map(|s| Some((*s, one(format!("power {s} at 0,0"))?)))).collect()
}

// ---------- painting

fn inks(t: &Theme) -> [Hsla; 7] {
    let light = t.mode == Mode::Light;
    let wire = quarter_kit::palette::wire(t);
    // As voltage::plan lays them: bodies, wires, parts, pins, texts, labels, junctions.
    [c(t.action).opacity(if light { 0.07 } else { 0.13 }), wire, c(t.ink), c(t.ink_2), c(t.ink), wire, wire]
}

/// Draws a schematic. `at` gives the place on the screen of a place in millimetres.
fn paint_plan(w: &mut Window, cx: &mut App, t: &Theme, p: &Plan, zoom: f32, at: &dyn Fn((f32, f32)) -> P<Pixels>, seen: Bounds<Pixels>, pale: f32) {
    let inks = inks(t);
    for layer in 0..p.layers.len() as u16 {
        let ink = inks[usize::from(layer).min(6)].opacity(pale);
        for i in p.items.iter().filter(|i| i.layer == layer) {
            let (a, b) = (at(i.room.0), at(i.room.1));
            if b.x < seen.left() || a.x > seen.right() || b.y < seen.top() || a.y > seen.bottom() {
                continue;
            }
            match &i.shape {
                Shape::Line { points, wide } => {
                    let mut l = PathBuilder::stroke(px((wide * zoom).clamp(1., 4.)));
                    l.move_to(at(points[0]));
                    points[1..].iter().for_each(|q| l.line_to(at(*q)));
                    if let Ok(path) = l.build() {
                        w.paint_path(path, ink);
                    }
                }
                Shape::Area(loops) => for l in loops.iter().filter(|l| l.len() > 2) {
                    let mut f = PathBuilder::fill();
                    f.add_polygon(&l.iter().map(|q| at(*q)).collect::<Vec<_>>(), true);
                    if let Ok(path) = f.build() {
                        w.paint_path(path, ink);
                    }
                },
                Shape::Text { at: q, text, high, turn, across, up } => {
                    let big = (high * zoom * 1.45).min(40.);
                    if big < 5. {
                        continue;
                    }
                    let mut m = at(*q);
                    let mut side = match across { Side::Start => TextAlign::Left, Side::End => TextAlign::Right, Side::Middle => TextAlign::Center };
                    // Words stay level here. One that stands upright in the file is written beside its place.
                    if turn.abs() > 45. {
                        m.y += px(match across { Side::Start => -big * 0.5, Side::End => big * 0.5, Side::Middle => 0. });
                        side = if *up == Side::End { TextAlign::Right } else { TextAlign::Center };
                    }
                    for (k, line) in text.lines().enumerate() {
                        let y = match up { _ if turn.abs() > 45. => -(big + 4.) / 2., Side::Start => 0., Side::Middle => -(big + 4.) / 2., Side::End => -(big + 3.) };
                        words(w, cx, t, point(m.x, m.y + px(y + k as f32 * big * 1.3)), line, big, ink, side, None);
                    }
                }
            }
        }
    }
}

fn picture(p: Arc<Plan>, t: &Theme) -> impl IntoElement {
    let t = t.clone();
    canvas(|_, _, _| (), move |b, (), w, cx| {
        let (a, z) = p.room;
        let zoom = (f32::from(b.size.width) / (z.0 - a.0).max(6.)).min(f32::from(b.size.height) / (z.1 - a.1).max(6.)) * 0.9;
        let (m, n) = (b.center(), ((a.0 + z.0) / 2., (a.1 + z.1) / 2.));
        paint_plan(w, cx, &t, &p, zoom, &|q| point(m.x + px((q.0 - n.0) * zoom), m.y + px((q.1 - n.1) * zoom)), b, 1.);
    })
    .flex_none()
    .w(px(34.))
    .h(px(30.))
}

/// The commands that do something on this page.
pub(crate) const HERE: &[&str] = &["file.new-board", "file.open", "file.save", "file.save-as", "edit.undo", "edit.redo", "edit.select-all", "edit.delete", "edit.turn", "edit.flip", "edit.flip-down", "edit.value", "edit.annotate", "edit.annotate-all", "tool.wire", "tool.ground", "tool.name", "tool.power", "tool.no-connect", "part.res", "part.cap", "part.ind", "part.diode", "view.fit", "view.in", "view.out", "view.sums", "app.settings"];

impl Volt {
    // ---------- opening and saving

    pub fn new_paper(&mut self, cx: &mut Context<Self>) {
        if self.ask_before_leaving(cx, |s, cx| s.new_paper(cx)) {
            return;
        }
        if self.may_leave(cx) {
            self.show_paper(Doc::new(), None, "Untitled".into(), cx);
        }
    }

    /// An empty schematic, without the questions of `new_paper`: for work that was never saved and comes back.
    pub(crate) fn show_new_paper(&mut self, cx: &mut Context<Self>) {
        self.show_paper(Doc::new(), None, "Untitled".into(), cx);
    }

    /// Opens a schematic to draw on it when it began here. Others are shown as before, and can be copied from there.
    pub fn open_own(&mut self, f: &Path, cx: &mut Context<Self>) -> bool {
        let Some(d) = Doc::open(f, &Known::here()).ok().filter(|d| d.ours() && d.locked().is_none()) else { return false };
        self.show_paper(d, Some(f.into()), f.file_stem().unwrap_or_default().to_string_lossy().into_owned(), cx);
        self.remember(f);
        self.bring_back_paper(cx);
        true
    }

    pub fn draw_on_copy(&mut self, cx: &mut Context<Self>) {
        let Some(f) = self.bench.as_ref().map(|b| b.path.clone()) else { return };
        match Doc::open(&f, &Known::here()) {
            Ok(d) if d.locked().is_some() => self.say(d.locked().unwrap_or_default().to_string(), false, cx),
            Ok(d) => {
                self.show_paper(d, Some(f.clone()), f.file_stem().unwrap_or_default().to_string_lossy().into_owned(), cx);
                self.say(format!("{WHY} The original is not changed. Changes are saved to a copy with a new name."), true, cx);
                self.bring_back_paper(cx);
            }
            Err(e) => self.say(format!("Could not open {}: {e}.", f.display()), false, cx),
        }
    }

    fn show_paper(&mut self, doc: Doc, path: Option<PathBuf>, title: String, cx: &mut Context<Self>) {
        let theme = self.theme.clone();
        let find = cx.new(|cx| Input::new("Find a symbol", theme.clone(), cx));
        cx.subscribe(&find, |s: &mut Self, _, e, cx| match e {
            InputEvent::Enter { .. } => if let Some(tool) = s.paper.as_ref().and_then(|p| list(p.find.read(cx).text(), &p.library).first().map(|x| x.2.clone())) {
                s.paper_take(tool, cx);
            },
            _ => cx.notify(),
        }).detach();
        let last = cx.new(|cx| Input::new("Last command, editable", theme, cx));
        cx.subscribe(&last, |s: &mut Self, i, e, cx| if matches!(e, InputEvent::Enter { .. }) {
            let line = i.read(cx).text().to_string();
            s.paper_again(&line, cx);
        }).detach();
        (self.bench, self.chip, self.sums, self.captures) = (None, None, None, None);
        (self.home, self.notice) = (false, None);
        self.shown += 1;
        let mut watch = quarter_kit::disk::Watch::default();
        watch.set(path.as_deref());
        self.paper = Some(Paper {
            plan: plan(&doc).unwrap_or_default(), doc, path, title, trial: None, things: vec![], found: vec![], scope: (vec![], vec![]), rest: None, aside: None, stop: Arc::default(), ticket: 0, tool: Tool::Pick, turn: 0, flip: ' ', picked: BTreeSet::new(), drag: None, pointer: (0, 0), zoom: 6., pan: (0., 0.), area: None, fit: true, find, open: None, boxes: vec![], land: None, said: None, last, pictures: pictures(), library: Arc::default(), seek: None, watch, bom: None, behind: false,
        });
        self.paper_changed(cx);
        // More than 200 MB of symbols, read beside.
        let read = cx.background_spawn(async { library::folder().map(|f| library::index(&f)).unwrap_or_default() });
        cx.spawn(async move |this, cx| {
            let all = Arc::new(read.await);
            this.update(cx, |s, cx| {
                if let Some(p) = &mut s.paper {
                    p.library = all;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// What was not saved last time in the schematic that was just shown. One that was never saved has no file.
    pub(crate) fn bring_back_paper(&mut self, cx: &mut Context<Self>) {
        let Some(p) = &mut self.paper else { return };
        let (file, was) = match &p.path {
            Some(f) => (f.clone(), p.doc.seen().to_string()),
            None => (unfiled("schematic"), String::new()),
        };
        let Some(d) = self.drafts.find(&file, &was) else { return };
        if p.doc.bring_back(&d.text).is_err() {
            let title = p.title.clone();
            return self.say_unread(&file, &title, cx);
        }
        p.behind = d.moved_on && p.path.is_some();
        let (told, good) = said(&p.title, p.behind);
        self.paper_changed(cx);
        self.say(told, good, cx);
    }

    pub(crate) fn paper_save(&mut self, elsewhere: bool, cx: &mut Context<Self>) {
        let Some(p) = &self.paper else { return };
        if let Some(f) = p.path.clone().filter(|_| !elsewhere && p.doc.ours()) {
            return self.paper_keep(&f, cx);
        }
        let dir = quarter_kit::save::dir(p.path.as_ref().and_then(|f| f.parent()));
        let name = format!("{}{}.kicad_sch", p.title.to_lowercase().replace(' ', "-"), if p.path.is_some() { "-copy" } else { "" });
        let shown = self.shown;
        let rx = cx.prompt_for_new_path(&dir, Some(&name));
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(f))) = rx.await {
                let f = quarter_kit::save::with_extension(f, "kicad_sch");
                quarter_kit::save::used(&f);
                this.update(cx, |s, cx| if s.shown == shown && s.paper.is_some() { s.paper_keep(&f, cx) } else { s.say(ANOTHER, false, cx) }).ok();
            }
        })
        .detach();
    }

    fn paper_keep(&mut self, f: &Path, cx: &mut Context<Self>) {
        let Some(p) = &mut self.paper else { return };
        if p.path.as_deref() == Some(f) && std::mem::take(&mut p.behind) {
            return self.say(quarter_kit::disk::CHANGED, false, cx);
        }
        let from = p.path.clone();
        let kept = mine::hold(f).and_then(|_turn| p.doc.keep(f, from.as_deref(), &Known::here()));
        match kept {
            Ok(notes) => {
                for d in [from.as_deref().unwrap_or(f), unfiled("schematic").as_path(), f] {
                    self.drafts.done(d);
                }
                p.watch.set(Some(f));
                (p.path, p.title) = (Some(f.into()), f.file_stem().unwrap_or_default().to_string_lossy().into_owned());
                self.remember(f);
                self.say([format!("Saved {}. KiCad can open this file.", f.display())].into_iter().chain(notes).collect::<Vec<_>>().join(" "), true, cx);
            }
            Err(e) => self.say(format!("Not saved: {e}."), false, cx),
        }
    }

    // ---------- commands

    /// Sends one command, and shows what came of it.
    fn paper_run(&mut self, c: &Command, cx: &mut Context<Self>) -> bool {
        let Some(p) = &mut self.paper else { return false };
        let done = p.doc.run(c);
        let good = done.is_ok();
        match done {
            Ok(d) => {
                // What is new is picked, except wires: after one comes the next.
                if !d.made.is_empty() {
                    p.picked = if matches!(c, Command::Wire(_)) { BTreeSet::new() } else { d.made.into_iter().collect() };
                }
                p.said = Some([few(&d.wrong), d.said.join(" ")].join(" ").trim().to_string()).filter(|s| !s.is_empty());
                p.last.update(cx, |i, cx| i.set(&c.to_string(), cx));
            }
            Err(e) => p.said = Some(format!("{}.", capital(&e))),
        }
        self.touched();
        self.paper_changed(cx);
        good
    }

    /// The last command with other values: it takes the place of the one that was done.
    fn paper_again(&mut self, line: &str, cx: &mut Context<Self>) {
        let Some(p) = &mut self.paper else { return };
        match line.parse::<Command>() {
            Err(e) => {
                p.said = Some(format!("{}.", capital(&e)));
                cx.notify();
            }
            // As it was done: nothing to do again.
            Ok(c) if p.doc.steps().0.last().is_some_and(|s| *s == c.to_string()) => {}
            Ok(c) => {
                let back = p.doc.undo();
                if !self.paper_run(&c, cx) && back && let Some(p) = &mut self.paper {
                    p.doc.redo();
                    self.paper_changed(cx);
                }
            }
        }
    }

    /// The BOM of the drawing as it is now, saved or not, with the sheets beside its file.
    pub(crate) fn paper_bom(&mut self, cx: &mut Context<Self>) {
        let Some(p) = &self.paper else { return };
        let text = p.doc.text().to_string();
        let name = p.path.as_ref().and_then(|f| f.file_name()).map_or_else(|| format!("{}.kicad_sch", p.title), |n| n.to_string_lossy().into_owned());
        let dir = p.path.as_ref().and_then(|f| f.parent().map(Path::to_path_buf));
        let (ticket, drawn) = (p.ticket, text.clone());
        let work = cx.background_spawn(async move { voltage::bom_out::make(&name, &text, &|n| dir.as_ref().and_then(|d| voltage::work::beside(d)(n))) });
        cx.spawn(async move |this, cx| {
            let out = work.await;
            this.update(cx, |s, cx| {
                // The drawing can be another one by now.
                if let Some(p) = s.paper.as_mut().filter(|p| p.ticket == ticket && p.doc.text() == drawn) {
                    p.bom = Some(out);
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// The drawing is another one now.
    fn paper_changed(&mut self, cx: &mut Context<Self>) {
        let Some(p) = &mut self.paper else { return };
        p.bom = None;
        p.things = things(&p.doc.root());
        (p.found, p.scope) = (check(&p.doc), scope(&p.doc));
        // The voltages are of the drawing before: none are shown until those of this one are worked out.
        (p.plan, p.rest, p.aside) = (plan(&p.doc).unwrap_or_default(), None, None);
        let there: BTreeSet<String> = p.things.iter().map(|t| t.id.clone()).collect();
        p.picked.retain(|i| there.contains(i));
        p.look_ahead();
        p.stop.store(true, Ordering::Relaxed);
        p.stop = Arc::default();
        p.ticket += 1;
        let (ticket, stop, wired, dir) = (p.ticket, p.stop.clone(), p.doc.wired(), p.path.as_ref().and_then(|f| f.parent().map(Path::to_path_buf)));
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(180)).await;
            let out = cx.background_spawn(async move { rest(&wired, &|n| dir.as_ref().and_then(|d| voltage::work::beside(d)(n)), &stop).ok() }).await;
            this.update(cx, |s, cx| {
                if let Some(p) = s.paper.as_mut().filter(|p| p.ticket == ticket) {
                    (p.rest, p.aside) = (out, None);
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
        self.paper_picked(cx);
    }

    /// Makes the boxes for the part that is picked.
    fn paper_picked(&mut self, cx: &mut Context<Self>) {
        let theme = self.theme.clone();
        let Some(p) = &mut self.paper else { return };
        let one = if p.picked.len() == 1 { p.things.iter().find(|t| p.picked.contains(&t.id)).cloned() } else { None };
        let fields: Vec<(&'static str, String)> = match &one {
            Some(t) if t.kind == What::Part => vec![("Reference", t.name.clone()), ("Value", t.value.clone()), ("Footprint", t.footprint.clone())],
            Some(t) if t.kind == What::Sign => vec![("Net", t.value.clone())],
            Some(t) if t.kind == What::Label => vec![("Net", t.name.clone())],
            _ => vec![],
        };
        p.land = one.as_ref().filter(|t| t.kind == What::Part).map(|t| {
            // A chip that is drawn in pieces has one footprint for all of them.
            let pins = p.things.iter().filter(|x| x.kind == What::Part && x.name == t.name).flat_map(|x| &x.pins).flat_map(|q| voltage::netlist::numbers(&q.0)).collect();
            voltage::footprints::Library::here(p.path.as_ref().and_then(|f| f.parent())).hold(&t.footprint, &pins)
        });
        let id = one.map(|t| t.id).unwrap_or_default();
        p.boxes = fields.into_iter().map(|(k, v)| {
            let i = cx.new(|cx| {
                let mut i = Input::new(k, theme.clone(), cx);
                i.set(&v, cx);
                i
            });
            let what = id.clone();
            cx.subscribe(&i, move |s: &mut Self, i, e, cx| if matches!(e, InputEvent::Enter { .. }) {
                let to = i.read(cx).text().trim().to_string();
                let Some(what) = s.paper.as_ref().map(|p| p.called(&what)) else { return };
                let c = match k { "Reference" => Command::Name { what, to }, "Footprint" => Command::Footprint { what, to }, _ => Command::Value { what, to } };
                s.paper_run(&c, cx);
            }).detach();
            (k, i)
        }).collect();
        cx.notify();
    }

    fn paper_take(&mut self, tool: Tool, cx: &mut Context<Self>) {
        if let Some(p) = &mut self.paper {
            (p.tool, p.turn, p.flip, p.said) = (tool, 0, ' ', None);
            p.picked.clear();
            p.look_ahead();
        }
        self.paper_picked(cx);
    }

    pub fn paper_escape(&mut self, cx: &mut Context<Self>) {
        let Some(p) = &mut self.paper else { return };
        p.tool = if matches!(&p.tool, Tool::Wire(w) if !w.is_empty()) { Tool::Wire(vec![]) } else { Tool::Pick };
        (p.drag, p.said, p.open) = (None, None, None);
        if p.tool == Tool::Pick {
            p.picked.clear();
        }
        p.look_ahead();
        self.notice = None;
        self.paper_picked(cx);
    }

    pub fn paper_command(&mut self, id: &str, w: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = &mut self.paper else { return };
        let picked: Vec<String> = p.picked.iter().map(|i| p.called(i)).collect();
        let ids: Vec<String> = p.picked.iter().cloned().collect();
        let held = matches!(p.tool, Tool::Part(_) | Tool::Power(_));
        match id {
            "file.save" => self.paper_save(false, cx),
            "file.save-as" => self.paper_save(true, cx),
            "edit.undo" | "edit.redo" => {
                if if id == "edit.undo" { p.doc.undo() } else { p.doc.redo() } {
                    p.said = None;
                    let last = p.doc.steps().0.last().map(|s| s.to_string()).unwrap_or_default();
                    p.last.update(cx, |i, cx| i.set(&last, cx));
                    self.touched();
                    self.paper_changed(cx);
                }
            }
            "edit.select-all" => {
                p.picked = p.things.iter().filter(|t| t.kind != What::Other).map(|t| t.id.clone()).collect();
                self.paper_picked(cx);
            }
            "edit.turn" if held => {
                p.turn = (p.turn + 1) % 4;
                p.look_ahead();
            }
            "edit.flip" | "edit.flip-down" if held => {
                let axis = if id == "edit.flip" { 'y' } else { 'x' };
                p.flip = if p.flip == axis { ' ' } else { axis };
                p.look_ahead();
            }
            "edit.turn" if !picked.is_empty() => _ = self.paper_run(&Command::Turn { what: picked, quarters: 1, anyway: false }, cx),
            "edit.flip" | "edit.flip-down" if !picked.is_empty() => _ = self.paper_run(&Command::Mirror { what: picked, axis: if id == "edit.flip" { 'y' } else { 'x' }, anyway: false }, cx),
            "edit.delete" if !picked.is_empty() => _ = self.paper_run(&Command::Delete(picked), cx),
            "edit.value" => if let [one] = &ids[..] {
                self.paper_open(Some(one.clone()), w, cx);
            },
            "edit.annotate" | "edit.annotate-all" => {
                let all = id == "edit.annotate-all";
                let plan = quarter_board::annotate::plan(std::slice::from_ref(&p.doc), &["this sheet".to_string()], all);
                p.said = Some(if let Some(f) = plan.fails.first().filter(|_| !all) {
                    format!("{f}. Nothing was numbered. \"Number all the parts again\" ends it.")
                } else if plan.changes.is_empty() {
                    "Every part has a number already.".to_string()
                } else {
                    match quarter_board::annotate::apply(std::slice::from_mut(&mut p.doc), &plan) {
                        Ok(()) => format!("{} parts numbered, from the top of the sheet down, a row at a time, left to right.", plan.changes.len()),
                        Err(e) => format!("Not numbered: {e}."),
                    }
                });
                self.touched();
                self.paper_changed(cx);
            }
            "tool.wire" => self.paper_take(Tool::Wire(vec![]), cx),
            "tool.ground" => self.paper_take(Tool::Power("GND".into()), cx),
            "tool.power" => self.paper_take(Tool::Power("+3V3".into()), cx),
            "tool.no-connect" => self.paper_take(Tool::NoConnect, cx),
            "tool.name" => self.paper_open(None, w, cx),
            "view.commands" => self.paper_seek(w, cx),
            "view.fit" => p.fit = true,
            "view.in" | "view.out" => if let Some(a) = p.area {
                self.paper_zoom(a.center(), if id == "view.in" { 1.25 } else { 0.8 });
            },
            _ => if let Some(part) = [("part.res", "R"), ("part.cap", "C"), ("part.ind", "L"), ("part.diode", "D")].iter().find(|x| x.0 == id) {
                self.paper_take(Tool::Part(part.1.into()), cx);
            },
        }
        cx.notify();
    }

    /// Opens a box on the sheet: for the value of a thing, or for a new label at the pointer.
    fn paper_open(&mut self, id: Option<String>, w: &mut Window, cx: &mut Context<Self>) {
        let theme = self.theme.clone();
        let Some(p) = &mut self.paper else { return };
        let (at, text) = match &id {
            Some(id) => match p.things.iter().find(|t| t.id == *id) {
                Some(t) if matches!(t.kind, What::Part | What::Sign) => ((t.room.0.0, t.room.0.1), t.value.clone()),
                Some(t) if t.kind == What::Label => (t.at, t.name.clone()),
                _ => return,
            },
            None => (catch(&p.things, p.pointer, p.reach(14.)).0, String::new()),
        };
        let input = cx.new(|cx| {
            let mut i = Input::new(if id.is_some() { "Value, such as 4k7" } else { "Net label, such as SDA" }, theme, cx);
            i.set(&text, cx);
            i.to_end(cx);
            i
        });
        w.focus(&input.read(cx).focus.clone(), cx);
        cx.subscribe_in(&input, w, |s, i, e, w, cx| match e {
            InputEvent::Enter { .. } => {
                let to = i.read(cx).text().trim().to_string();
                let Some((o, what)) = s.paper.as_mut().and_then(|p| p.open.take().map(|o| { let w = o.id.as_ref().map(|i| p.called(i)); (o, w) })) else { return };
                w.focus(&s.focus, cx);
                if to.is_empty() {
                    return cx.notify();
                }
                let c = match what {
                    Some(what) => Command::Value { what, to },
                    None => Command::Label { name: to, at: Spot::At(o.at), turn: 0 },
                };
                s.paper_run(&c, cx);
            }
            InputEvent::Escape => {
                s.paper.as_mut().into_iter().for_each(Paper::put_away);
                w.focus(&s.focus, cx);
                cx.notify();
            }
            _ => {}
        })
        .detach();
        // Or the sheet takes the keys back at the end of this press.
        w.prevent_default();
        p.open = Some(Open { at, id, input });
        cx.notify();
    }

    /// Every command by its name while typing, and a line in the words of the file does what it says.
    fn paper_seek(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let theme = self.theme.clone();
        let Some(p) = &mut self.paper else { return };
        let input = cx.new(|cx| Input::new("Command, such as: wire R1.2 C1.1", theme, cx));
        w.focus(&input.read(cx).focus.clone(), cx);
        cx.subscribe_in(&input, w, |s, i, e, w, cx| match e {
            InputEvent::Enter { .. } => {
                let text = i.read(cx).text().trim().to_string();
                let first = s.paper_found(&text, cx).first().map(|f| f.0);
                s.paper.as_mut().into_iter().for_each(Paper::put_away);
                w.focus(&s.focus, cx);
                match (text.parse::<Command>(), first) {
                    (Ok(c), _) => _ = s.paper_run(&c, cx),
                    (_, Some(id)) => s.command(id, w, cx),
                    (Err(e), None) => if let Some(p) = &mut s.paper {
                        p.said = Some(format!("{}.", capital(&e)));
                    },
                }
                cx.notify();
            }
            InputEvent::Escape => {
                s.paper.as_mut().into_iter().for_each(Paper::put_away);
                w.focus(&s.focus, cx);
                cx.notify();
            }
            _ => cx.notify(),
        })
        .detach();
        w.prevent_default();
        p.seek = Some(input);
        cx.notify();
    }

    /// The commands of this page that hold what was typed, with their keys.
    fn paper_found(&self, typed: &str, cx: &App) -> Vec<(&'static str, &'static str, String)> {
        let typed = typed.to_lowercase();
        crate::state::COMMANDS.iter().filter(|x| HERE.contains(&x.0) && typed.split_whitespace().all(|w| x.1.to_lowercase().contains(w))).map(|x| (x.0, x.1, key_text(&self.key_of(x.0, cx)))).collect()
    }

    // ---------- the pointer

    fn paper_zoom(&mut self, at: P<Pixels>, by: f32) {
        let Some(p) = &mut self.paper else { return };
        let Some(a) = p.area else { return };
        let on = p.on_sheet(at);
        p.zoom = (p.zoom * by).clamp(0.6, 60.);
        p.pan = (f32::from(at.x - a.left()) - on.0 as f32 / MM * p.zoom, f32::from(at.y - a.top()) - on.1 as f32 / MM * p.zoom);
    }

    fn paper_down(&mut self, e: &MouseDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        w.focus(&self.focus, cx);
        let Some(p) = &mut self.paper else { return };
        p.open = None;
        p.pointer = p.on_sheet(e.position);
        if e.button == MouseButton::Right && p.tool != Tool::Pick {
            return self.paper_escape(cx);
        }
        if e.button != MouseButton::Left {
            p.drag = Some(Drag::Pan(e.position, p.pan));
            return cx.notify();
        }
        let (at, met) = catch(&p.things, p.pointer, p.reach(14.));
        match p.tool.clone() {
            Tool::Pick => {
                let hit = under(&p.things, p.pointer, p.reach(6.)).filter(|t| t.kind != What::Other).map(|t| t.id.clone());
                match hit {
                    Some(id) if e.click_count == 2 => {
                        p.picked = [id.clone()].into();
                        self.paper_picked(cx);
                        return self.paper_open(Some(id), w, cx);
                    }
                    Some(id) => {
                        if e.modifiers.shift {
                            if !p.picked.remove(&id) {
                                p.picked.insert(id);
                            }
                        } else if !p.picked.contains(&id) {
                            p.picked = [id].into();
                        }
                        p.drag = Some(Drag::Move(p.pointer, (0, 0)));
                    }
                    None => {
                        if !e.modifiers.shift {
                            p.picked.clear();
                        }
                        p.drag = Some(Drag::Box(p.pointer, p.pointer));
                    }
                }
                p.said = None;
                self.paper_picked(cx);
            }
            Tool::Wire(mut before) => {
                if before.last() == Some(&at) && e.click_count < 2 {
                    return;
                }
                if before.is_empty() {
                    p.tool = Tool::Wire(vec![at]);
                } else if met.is_some() || e.click_count >= 2 {
                    if before.last() != Some(&at) {
                        before.push(at);
                    }
                    p.tool = Tool::Wire(vec![]);
                    if before.len() > 1 {
                        self.paper_run(&Command::Wire(before.into_iter().map(Spot::At).collect()), cx);
                    }
                } else {
                    before.push(at);
                    p.tool = Tool::Wire(before);
                }
            }
            Tool::Part(_) | Tool::Power(_) | Tool::NoConnect => if let Some(c) = p.next() {
                if self.paper_run(&c, cx) && !e.modifiers.shift && !matches!(c, Command::NoConnect(_)) && let Some(p) = &mut self.paper {
                    p.tool = Tool::Pick;
                }
            },
        }
        if let Some(p) = &mut self.paper {
            p.look_ahead();
        }
        cx.notify();
    }

    fn paper_moved(&mut self, e: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = &mut self.paper else { return };
        let before = (p.next(), p.trial.is_some());
        p.pointer = p.on_sheet(e.position);
        let here = p.pointer;
        match &mut p.drag {
            Some(Drag::Pan(from, pan)) => p.pan = (pan.0 + f32::from(e.position.x - from.x), pan.1 + f32::from(e.position.y - from.y)),
            Some(Drag::Move(from, by)) => *by = snap((here.0 - from.0, here.1 - from.1)),
            Some(Drag::Box(_, to)) => *to = here,
            None => {}
        }
        // Only a step of the grid changes what would come of it.
        if p.next() != before.0 || !before.1 {
            p.look_ahead();
        }
        cx.notify();
    }

    fn paper_up(&mut self, _: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = &mut self.paper else { return };
        let next = p.next();
        match p.drag.take() {
            Some(Drag::Move(_, by)) if by != (0, 0) => if let Some(c) = next {
                self.paper_run(&c, cx);
            },
            Some(Drag::Box(a, b)) => {
                let r = ((a.0.min(b.0), a.1.min(b.1)), (a.0.max(b.0), a.1.max(b.1)));
                p.picked.extend(p.things.iter().filter(|t| t.kind != What::Other && t.room.0.0 >= r.0.0 && t.room.0.1 >= r.0.1 && t.room.1.0 <= r.1.0 && t.room.1.1 <= r.1.1).map(|t| t.id.clone()));
                self.paper_picked(cx);
            }
            _ => {}
        }
        cx.notify();
    }

    fn paper_wheel(&mut self, e: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        let d = e.delta.pixel_delta(px(30.));
        // A trackpad moves the sheet; a wheel, or Ctrl with either, goes closer to what is under the pointer.
        if matches!(e.delta, ScrollDelta::Pixels(_)) && !e.modifiers.control && !e.modifiers.platform {
            if let Some(p) = &mut self.paper {
                p.pan = (p.pan.0 + f32::from(d.x), p.pan.1 + f32::from(d.y));
            }
        } else {
            self.paper_zoom(e.position, (f32::from(d.y) / 200.).exp());
        }
        cx.notify();
    }

    fn paper_paint(&mut self, b: Bounds<Pixels>, w: &mut Window, cx: &mut App) {
        let t = self.theme.clone();
        let Some(p) = &mut self.paper else { return };
        p.area = Some(b);
        if p.fit && b.size.width > px(50.) {
            // An empty sheet begins with room for a small circuit.
            let r = p.room().unwrap_or(((30., 25.), (170., 115.)));
            let (wide, high) = ((r.1.0 - r.0.0).max(20.), (r.1.1 - r.0.1).max(20.));
            p.zoom = ((f32::from(b.size.width) - 80.) / wide).min((f32::from(b.size.height) - 80.) / high).clamp(0.6, 11.);
            let m = ((r.0.0 + r.1.0) / 2., (r.0.1 + r.1.1) / 2.);
            p.pan = (f32::from(b.size.width) / 2. - m.0 * p.zoom, f32::from(b.size.height) / 2. - m.1 * p.zoom);
            p.fit = false;
        }
        let Some(o) = p.origin() else { return };
        let zoom = p.zoom;
        if quarter_kit::prefs(cx).on("sheet.grid") {
            let mut step = 2.54 * zoom;
            while step < 14. {
                step *= 2.;
            }
            let dot = c(t.line_strong).opacity(0.8);
            let mut y = p.pan.1.rem_euclid(step);
            while y < f32::from(b.size.height) {
                let mut x = p.pan.0.rem_euclid(step);
                while x < f32::from(b.size.width) {
                    w.paint_quad(fill(Bounds::new(b.origin + point(px(x - 0.7), px(y - 0.7)), size(px(1.4), px(1.4))), dot));
                    x += step;
                }
                y += step;
            }
        }
        let (picked, wrong) = (c(t.action), c(t.removed_ink));
        for x in p.things.iter().filter(|x| p.picked.contains(&x.id) && p.trial.is_none()) {
            let (a, z) = (p.on_screen(x.room.0), p.on_screen(x.room.1));
            w.paint_quad(fill(Bounds::from_corners(point(a.x - px(5.), a.y - px(5.)), point(z.x + px(5.), z.y + px(5.))), picked.opacity(0.14)).corner_radii(px(5.)));
        }
        let shown = p.trial.clone().unwrap_or_else(|| p.plan.clone());
        paint_plan(w, cx, &t, &shown, zoom, &|q| point(o.x + px(q.0 * zoom), o.y + px(q.1 * zoom)), b, 1.);
        let ring = |w: &mut Window, m: P<Pixels>, r: f32, ink: Hsla| w.paint_quad(gpui::fill(Bounds::centered_at(m, size(px(2. * r), px(2. * r))), ink.opacity(0.3)).corner_radii(px(r)));
        if p.trial.is_none() {
            for f in &p.found {
                ring(w, p.on_screen(f.at), 6., wrong);
            }
            // As large as the names, up to a size that is read well. Where the names cannot be read, these are not shown.
            let big = (1.27 * zoom * 1.45).min(10.5);
            if big >= 5. && quarter_kit::prefs(cx).on("sheet.volts") && let Some(r) = &p.rest {
                let high = big / 1.45 / zoom;
                if p.aside.as_ref().is_none_or(|a| a.0 != high) {
                    let marks: Vec<_> = r.volts.iter().map(|(at, v, _)| ((at.0 as f32 / MM, at.1 as f32 / MM), si(*v, "V"))).collect();
                    p.aside = Some((high, aside(&p.plan, &marks, high)));
                }
                for ((_, v, named), room) in r.volts.iter().zip(p.aside.iter().flat_map(|a| &a.1)) {
                    let Some(room) = room else { continue };
                    let (a, z) = (point(o.x + px(room.0.0 * zoom), o.y + px(room.0.1 * zoom)), point(o.x + px(room.1.0 * zoom), o.y + px(room.1.1 * zoom)));
                    // What only the name of a sign says has another colour than what was worked out.
                    let (ink, back) = if *named { (c(t.ink_3), c(t.surface_sunken)) } else { (c(t.action_soft_ink), c(t.action_soft)) };
                    w.paint_quad(fill(Bounds::from_corners(a, z), back).corner_radii(px(big * 0.4)));
                    words(w, cx, &t, point((a.x + z.x) / 2., (a.y + z.y) / 2. - px((big + 4.) / 2.)), &si(*v, "V"), big, ink, TextAlign::Center, None);
                }
            }
        }
        // What the press will meet, said before it.
        if p.drag.is_none() && matches!(p.tool, Tool::Wire(_) | Tool::Power(_) | Tool::NoConnect) {
            let (at, met) = catch(&p.things, p.pointer, p.reach(14.));
            let m = p.on_screen(at);
            ring(w, m, if met.is_some() { 7. } else { 4. }, if met.is_some() { picked } else { c(t.ink_3) });
            if let Some(name) = met {
                words(w, cx, &t, point(m.x + px(14.), m.y - px(28.)), &name, 12., c(t.action_soft_ink), TextAlign::Left, Some(c(t.action_soft)));
            }
        }
        if let Some(Drag::Box(a, z)) = p.drag {
            let (a, z) = (p.on_screen(a), p.on_screen(z));
            let r = Bounds::from_corners(point(a.x.min(z.x), a.y.min(z.y)), point(a.x.max(z.x), a.y.max(z.y)));
            w.paint_quad(fill(r, picked.opacity(0.07)));
            w.paint_quad(gpui::fill(r, picked.opacity(0.1)).corner_radii(px(6.)));
        }
    }

    // ---------- the page

    pub fn paper_bar(&self, end: Div, cx: &Context<Self>) -> AnyElement {
        let t = &self.theme;
        let Some(p) = &self.paper else { return div().into_any_element() };
        let tool = |id: &'static str, name: &'static str, text: &str, on: bool| control(icon_button(t, id, name, self.tip(text, id, cx), on, cx.listener(move |s, _, w, cx| s.command(id, w, cx))), cx);
        let line = || div().w(px(12.));
        div().flex().flex_1().min_w_0().items_center().gap_1()
            .child(control(div(), cx).id("home").role(Role::Button).aria_label("Start page").flex().flex_none().items_center().gap_2().h(px(32.)).px_1p5().rounded_lg().cursor_pointer().hover(|h| h.bg(c(t.surface_hover))).child(quarter_kit::brand::mark(t)).child(div().text_size(px(quarter_kit::scale::BODY)).font_weight(FontWeight::SEMIBOLD).child(p.title.clone())).when(p.doc.is_dirty(), |d| d.child(div().size(px(7.)).rounded_full().bg(c(t.action)))).on_click(cx.listener(|s, _, w, cx| {
                let page = s.start.page;
                s.to_start(page, w, cx);
            })))
            .child(self.menu.clone())
            .child(div().w(px(10.)))
            .child(tool("file.open", "folder-open", "Open", false))
            .child(tool("file.save", "save", "Save", false))
            .child(line())
            .child(tool("edit.undo", "undo-2", "Undo", false))
            .child(tool("edit.redo", "redo-2", "Redo", false))
            .child(tool("edit.annotate", "hash", "Number the parts", false))
            .child(line())
            .child(tool("tool.wire", "wire", "Draw wire", matches!(p.tool, Tool::Wire(_))))
            .child(tool("tool.ground", "ground", "Place ground", p.tool == Tool::Power("GND".into())))
            .child(tool("tool.name", "pin", "Place net label", false))
            .child(tool("tool.no-connect", "x", "Place no-connect flag", p.tool == Tool::NoConnect))
            .child(tool("view.fit", "maximize", "Zoom to fit", false))
            .child(div().flex_1())
            .child(end)
            .child(div().w(px(6.)))
            .into_any_element()
    }

    pub fn paper_page(&self, p: &Paper, window: f32, cx: &Context<Self>) -> Div {
        let t = &self.theme;
        let (what, keys) = p.hint(&|id| key_text(&self.key_of(id, cx)));
        let fits = foot::foot(window, p.said.as_ref().unwrap_or(&what), if p.said.is_none() { &keys } else { "" }, !p.doc.steps().0.is_empty());
        let foot = div().flex().flex_none().items_center().gap_3().h(px(34.)).px_3()
            .child(div().flex().flex_1().min_w_0().items_center().gap_2().child(match &p.said {
                Some(s) => div().truncate().text_color(c(t.removed_ink)).child(s.clone()),
                None => div().truncate().font_weight(FontWeight::MEDIUM).child(what),
            }).when(fits.keys, |d| d.child(div().flex_none().text_size(px(quarter_kit::scale::LABEL)).text_color(c(t.ink_3)).child(keys))))
            .when(fits.last > 0., |d| d.child(div().flex_none().text_size(px(quarter_kit::scale::LABEL)).text_color(c(t.ink_3)).child("Last")).child(div().flex_none().w(px(fits.last)).overflow_hidden().h(px(24.)).px_2().flex().items_center().rounded_md().bg(c(t.field)).font_family(t.font_mono).text_size(px(quarter_kit::scale::NOTE)).child(p.last.clone())));
        let copy = p.path.is_some() && !p.doc.ours();
        // The sheet has a width of its own, so that no words in it can push the panel at the right out of the window.
        quarter_kit::dock::split(&t).flex_1().min_w_0().min_h_0()
            .child(self.paper_list(p, cx))
            .child(quarter_kit::dock::region(t).relative().flex().flex_col().flex_grow(1.).flex_shrink(1.).w(px(foot::middle(window))).min_w_0().min_h_0().overflow_hidden()
                .when(copy, |d| d.child(div().flex_none().px_3().py_1p5().text_size(px(quarter_kit::scale::LABEL)).text_color(c(t.ink_2)).child(format!("{WHY} The original is not changed. Changes are saved to a copy with a new name."))))
                .child(self.paper_sheet(p, cx)).child(foot)
                .children(p.seek.as_ref().map(|i| {
                    let rows = self.paper_found(i.read(cx).text(), cx).into_iter().take(12).map(|(id, title, keys)| {
                        quarter_kit::reach(t, div().id(SharedString::from(format!("seek {id}")))).role(Role::Button).aria_label(title).flex().items_center().gap_3().h(px(28.)).px_2().rounded_md().cursor_pointer().hover(|h| h.bg(c(t.surface_hover))).child(div().flex_1().child(title)).child(div().text_size(px(quarter_kit::scale::LABEL)).text_color(c(t.ink_3)).child(keys))
                            .on_click(cx.listener(move |s, _, w, cx| {
                                s.paper.as_mut().into_iter().for_each(Paper::put_away);
                                s.command(id, w, cx);
                            }))
                    });
                    div().absolute().top(px(24.)).left_0().right_0().flex().justify_center().child(quarter_kit::dock::region(t).occlude().flex().flex_col().w(px(460.)).p_2().gap_1().shadow_lg()
                        .child(div().h(px(32.)).px_2().flex().items_center().rounded_md().bg(c(t.field)).child(i.clone())).children(rows))
                })))
            .child(self.paper_side(p, cx))
    }

    fn paper_sheet(&self, p: &Paper, cx: &Context<Self>) -> Div {
        let me = cx.entity();
        let t = &self.theme;
        div().relative().flex_1().min_h_0().child(
            div().id("board-sheet").role(Role::Canvas).aria_label("Schematic").size_full().overflow_hidden()
                .cursor(match (&p.tool, &p.drag) { (_, Some(Drag::Pan(..))) => CursorStyle::ClosedHand, (Tool::Pick, _) => CursorStyle::Arrow, _ => CursorStyle::Crosshair })
                .on_mouse_down(MouseButton::Left, cx.listener(Self::paper_down))
                .on_mouse_down(MouseButton::Middle, cx.listener(Self::paper_down))
                .on_mouse_down(MouseButton::Right, cx.listener(Self::paper_down))
                .on_mouse_move(cx.listener(Self::paper_moved))
                .on_mouse_up(MouseButton::Left, cx.listener(Self::paper_up))
                .on_mouse_up(MouseButton::Middle, cx.listener(Self::paper_up))
                .on_mouse_up(MouseButton::Right, cx.listener(Self::paper_up))
                .on_mouse_up_out(MouseButton::Left, cx.listener(Self::paper_up))
                .on_scroll(cx.listener(Self::paper_wheel))
                .child(canvas(|_, _, _| (), move |b, (), w, cx| me.update(cx, |s, cx| s.paper_paint(b, w, cx))).size_full())
                .children(p.open.as_ref().map(|o| {
                    let (m, a) = (p.on_screen(o.at), p.area.map_or_else(Default::default, |a| a.origin));
                    div().absolute().left(m.x - a.x).top(m.y - a.y - px(36.)).w(px(210.)).h(px(28.)).px_2().flex().items_center().rounded_md().shadow_md().bg(c(t.surface)).child(o.input.clone())
                })),
        )
    }

    fn paper_list(&self, p: &Paper, cx: &Context<Self>) -> Div {
        let t = &self.theme;
        let mut rows: Vec<AnyElement> = vec![];
        let mut group = "";
        for (name, title, tool) in list(p.find.read(cx).text(), &p.library) {
            let of = match &tool { Tool::Part(p) if p.contains(':') => "KiCad libraries on this computer", Tool::Part(_) => "Components", _ => "Power symbols" };
            if of != group {
                group = of;
                rows.push(div().px_2().pt_2().pb_0p5().child(small_title(t, group)).into_any_element());
            }
            let on = p.tool == tool;
            let seen = p.pictures.iter().find(|x| x.0 == name).map(|x| picture(x.1.clone(), t));
            rows.push(quarter_kit::reach(t, div().id(SharedString::from(format!("take {name}")))).role(Role::Button).aria_label(SharedString::from(title.clone())).flex().flex_none().items_center().gap_2().min_h(px(38.)).px_1p5().mx_1().rounded_lg().cursor_pointer().when(on, |d| d.bg(c(t.surface_selected))).when(!on, |d| d.hover(|h| h.bg(c(t.surface_hover))))
                .children(seen)
                .child(div().flex_1().min_w_0().py(px(3.)).text_size(px(quarter_kit::scale::LABEL)).line_height(relative(1.2)).when(name.contains(':'), |d| d.child(div().font_weight(FontWeight::MEDIUM).child(name.clone()))).child(title))
                .on_click(cx.listener(move |s, _, w, cx| {
                    w.focus(&s.focus, cx);
                    s.paper_take(tool.clone(), cx);
                }))
                .into_any_element());
        }
        if rows.is_empty() {
            rows.push(div().p_3().text_size(px(quarter_kit::scale::LABEL)).text_color(c(t.ink_3)).child("No symbol found. Try a different word, such as resistor or LDO.").into_any_element());
        }
        quarter_kit::dock::region(t).flex().flex_col().flex_none().w(px(foot::LIST)).min_h_0()
            .child(div().flex_none().p_2().child(div().h(px(28.)).px_2().flex().items_center().rounded_md().bg(c(t.surface_hover)).child(p.find.clone())))
            .child(div().id("board-list").flex().flex_col().flex_1().min_h_0().overflow_y_scroll().follows_focus().pb_2().children(rows))
    }

    fn paper_side(&self, p: &Paper, cx: &Context<Self>) -> Div {
        let t = &self.theme;
        let boxes = p.boxes.iter().map(|(k, i)| div().flex().items_center().gap_2().child(div().flex_none().w(px(70.)).text_color(c(t.ink_3)).child(*k)).child(div().flex_1().min_w_0().h(px(28.)).px_2().flex().items_center().rounded_md().bg(c(t.surface_hover)).child(i.clone())));
        let found = p.found.iter().take(60).enumerate().map(|(i, f)| {
            let (at, ids) = (f.at, f.ids.clone());
            quarter_kit::reach(t, div().id(("found", i))).role(Role::ListItem).aria_label(SharedString::from(f.text.clone())).flex().flex_none().items_start().gap_2().p_1p5().rounded_lg().cursor_pointer().hover(|h| h.bg(c(t.surface_hover))).child(div().pt_0p5().child(icon("alert", 14., c(t.removed_ink)))).child(div().flex_1().min_w_0().line_height(relative(1.35)).child(f.text.clone()))
                .on_click(cx.listener(move |s, _, _, cx| {
                    if let Some(p) = &mut s.paper {
                        p.picked = ids.iter().cloned().collect();
                        if let Some(a) = p.area {
                            p.pan = (f32::from(a.size.width) / 2. - at.0 as f32 / MM * p.zoom, f32::from(a.size.height) / 2. - at.1 as f32 / MM * p.zoom);
                        }
                    }
                    s.paper_picked(cx);
                }))
        });
        let quiet = |s: &str| div().text_size(px(quarter_kit::scale::LABEL)).text_color(c(t.ink_3)).line_height(relative(1.4)).child(s.to_string());
        let (named, worked) = p.rest.iter().flat_map(|r| &r.volts).fold((0, 0), |n, v| if v.2 { (n.0 + 1, n.1) } else { (n.0, n.1 + 1) });
        let colours = match (named, worked) {
            (0, 0) => None,
            (0, _) => Some("Voltages on the schematic are simulated."),
            (_, 0) => Some("Gray voltages are assumed from the names of the power symbols. Nothing was simulated."),
            _ => Some("Blue voltages are simulated. Gray voltages are assumed from the names of the power symbols."),
        };
        let said: Vec<String> = colours.map(String::from).into_iter().chain(p.rest.iter().flat_map(|r| r.said.iter().cloned())).collect();
        let many = p.boxes.is_empty() && !p.picked.is_empty();
        // What was done, the last first. Pressing one goes back to just after it, and nothing is lost by that.
        let (past, next) = p.doc.steps();
        let now = past.len();
        let all: Vec<(usize, String)> = past.iter().chain(&next).enumerate().map(|(i, s)| (i + 1, s.to_string())).collect();
        let done: Vec<AnyElement> = all.into_iter().rev().take(200).chain((now > 0 || !next.is_empty()).then(|| (0, "As opened".to_string()))).map(|(i, s)| {
            quarter_kit::reach(t, div().id(("step", i))).role(Role::Button).aria_label(SharedString::from(s.clone())).aria_selected(i == now).flex_none().px_1p5().py(px(2.)).rounded_md().cursor_pointer().truncate().font_family(t.font_mono).text_size(px(quarter_kit::scale::NOTE)).text_color(c(if i > now { t.ink_3 } else { t.ink_2 })).when(i == now, |d| d.bg(c(t.surface_selected))).hover(|h| h.bg(c(t.surface_hover))).child(s)
                .on_click(cx.listener(move |s, _, _, cx| {
                    if s.paper.as_mut().is_some_and(|p| p.doc.go_to(i)) {
                        s.touched();
                        s.paper_changed(cx);
                    }
                }))
                .into_any_element()
        }).collect();
        quarter_kit::dock::region(t).flex().flex_col().flex_none().w(px(foot::SIDE)).min_h_0()
            .child(div().flex().flex_col().flex_none().gap_1p5().p_3()
                .child(small_title(t, "Properties"))
                .children(boxes)
                .when(!p.boxes.is_empty(), |d| d.child(quiet("Press Return to apply.")))
                .children(p.land.as_ref().map(|(answer, about)| {
                    let ink = match answer { quarter_report::Answer::Crossed => t.removed_ink, quarter_report::Answer::NotChecked(_) => t.changed_ink, quarter_report::Answer::Held => t.added_ink };
                    let said = format!("Footprint: {}. {about}{}", answer.word(), if answer.why().is_empty() { ".".to_string() } else { format!(". {}", answer.why()) });
                    div().id("footprint-check").role(Role::ListItem).aria_label(SharedString::from(said.clone())).text_size(px(quarter_kit::scale::LABEL)).text_color(c(ink)).line_height(relative(1.4)).child(said)
                }))
                .when(many, |d| d.child(quiet(&format!("{} items selected.", p.picked.len()))))
                .when(p.picked.is_empty(), |d| d.child(quiet("Click a component to see its reference, value and footprint."))))
            .child(div().id("board-found").flex().flex_col().flex_1().min_h_0().overflow_y_scroll().follows_focus().p_3().gap_1()
                .children(p.bom.as_ref().map(|b| div().flex().flex_col().flex_none().gap_1().pb_3().children(self.bom_view(b, cx))))
                .child(small_title(t, headline(p.found.len())))
                .children(found)
                .child(quiet(&format!("Checked ({}): {}.", p.scope.0.len(), p.scope.0.join(", "))))
                .child(quiet(&format!("Not checked: {}.", p.scope.1.join(", "))))
                .child(div().text_size(px(quarter_kit::scale::LABEL)).line_height(relative(1.4)).child(REST))
                .when(!done.is_empty(), |d| d.child(div().pt_3().child(small_title(t, "History"))).children(done))
                .when(!said.is_empty(), |d| d.child(div().pt_3().child(small_title(t, "DC operating point"))).children(said.iter().take(30).map(|s| quiet(s)))))
            .child(div().flex().flex_none().flex_wrap().gap_2().p_3()
                .child(self.bom_button(cx))
                .when(!p.doc.ours() && p.path.is_some(), |d| d.child(button(t, "paper-copy", "Save a copy…", Some("copy"), Kind::Quiet, cx.listener(|s, _, _, cx| s.paper_save(true, cx))))))
    }
}

/// The list at the left for what was typed: what it is called, its title, and the tool that it puts in hand.
fn list(typed: &str, library: &[Found]) -> Vec<(String, String, Tool)> {
    let typed = typed.trim();
    let low = typed.to_lowercase();
    let mut out: Vec<(String, String, Tool)> = search(typed).into_iter().map(|p| (p.name.to_string(), p.title.to_string(), Tool::Part(p.name.into()))).collect();
    let sign = |s: &str| (s.to_string(), if s == FLAG { "PWR_FLAG, marks a net as powered".to_string() } else { s.to_string() }, Tool::Power(s.into()));
    let mut signs: Vec<&str> = SIGNS.iter().copied().chain([FLAG]).filter(|s| low.is_empty() || s.to_lowercase().contains(&low) || "power symbol".contains(&low)).collect();
    signs.sort_by_key(|s| !s.to_lowercase().starts_with(&low));
    // "+1V8" is no part, and any net can have a sign.
    let new = out.is_empty() && signs.is_empty() && (typed.starts_with(['+', '-']) || typed.len() > 1 && typed.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_'));
    // Who types "+" or "gnd" wants a sign first.
    if !low.is_empty() && signs.iter().any(|s| s.to_lowercase().starts_with(&low)) {
        let parts = std::mem::take(&mut out);
        out.extend(signs.iter().map(|s| sign(s)));
        out.extend(parts);
    } else {
        out.extend(signs.iter().map(|s| sign(s)));
    }
    if new {
        out.push((typed.into(), format!("Power symbol {typed}"), Tool::Power(typed.into())));
    }
    if typed.chars().count() > 1 {
        out.extend(library::search(library, typed, 40).into_iter().map(|f| (f.name.clone(), f.about.clone(), Tool::Part(f.name.clone()))));
    }
    out
}

fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
}

#[cfg(test)]
mod tests {
    use super::{Tool, list, plan, whole};

    #[test]
    fn the_whole_drawing_has_its_texts_in_it() {
        let mut d = quarter_board::Doc::new();
        d.say("place Conn_2 at 50.8,50.8 value \"3.3 V out to the sensor\"").unwrap();
        let r = whole(&plan(&d).unwrap(), true).unwrap();
        // 23 letters beside a body that ends at 52.07.
        assert!(r.1.0 > 52.07 + 1.27 + 23., "{r:?}");
        assert!(whole(&plan(&quarter_board::Doc::new()).unwrap(), true).is_none());
    }

    #[test]
    fn the_list_offers_what_was_typed_first() {
        let first = |t: &str| list(t, &[]).first().map(|x| x.2.clone());
        assert_eq!(first("res"), Some(Tool::Part("R".into())));
        assert_eq!(first("gnd"), Some(Tool::Power("GND".into())));
        assert_eq!(first("+3"), Some(Tool::Power("+3V3".into())));
        assert_eq!(first("+1V8"), Some(Tool::Power("+1V8".into())));
        assert_eq!(first("zzz"), None);
    }
}

#[cfg(test)]
mod window_tests {
    use super::*;

    /// The line under the boxes, as the window draws it.
    fn line(cx: &mut gpui::VisualTestContext) -> String {
        cx.simulate_accessibility_activation();
        cx.run_until_parked();
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
        let json = cx.update(|w, _| w.debug_a11y_tree_json()).expect("an accessibility tree");
        let v: serde_json::Value = serde_json::from_str(&json).unwrap();
        v["nodes"].as_object().expect("nodes").values().find(|n| n["element_id"].as_str().is_some_and(|i| i.contains("footprint-check"))).and_then(|n| n["aria"]["label"].as_str()).unwrap_or_default().to_string()
    }

    /// The labels of what the window draws with this role, or of the rows whose id begins with this name.
    fn all(cx: &mut gpui::VisualTestContext, role: &str, name: &str) -> Vec<String> {
        cx.simulate_accessibility_activation();
        cx.run_until_parked();
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
        let json = cx.update(|w, _| w.debug_a11y_tree_json()).expect("an accessibility tree");
        let v: serde_json::Value = serde_json::from_str(&json).unwrap();
        v["nodes"].as_object().expect("nodes").values().filter(|n| n["aria"]["role"] == role && n["element_id"].as_str().is_some_and(|i| i.contains(name))).filter_map(|n| n["aria"]["label"].as_str().map(String::from)).collect()
    }

    /// Row 66 on the editing page: a copy of a schematic is open to be drawn on, Make BOM is there, gives the BOM of the
    /// drawing as it is, and an edit puts that BOM away.
    #[gpui::test]
    fn the_editing_page_makes_a_bom_and_an_edit_puts_it_away(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("voltage-ui-paper-bom-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("board.kicad_sch");
        std::fs::write(&file, include_str!("../../voltage/tests/data/simulate/board.kicad_sch")).unwrap();
        cx.update(|cx| quarter_kit::settings::init("Voltage", &[], cx));
        let (v, cx) = cx.add_window_view(|window, cx| Volt::new(None, window, cx));
        v.update_in(cx, |v, _, cx| v.open(&file, cx));
        cx.run_until_parked();
        v.update_in(cx, |v, _, cx| v.draw_on_copy(cx));
        cx.run_until_parked();
        assert!(v.read_with(cx, |v, _| v.paper.is_some()), "the copy is open to be drawn on");
        assert!(all(cx, "Button", "board-bom").contains(&"Make BOM".to_string()), "the button is on the editing page");
        assert!(all(cx, "ListItem", "\"bom\"").is_empty(), "no BOM before it is asked for");
        v.update_in(cx, |v, _, cx| v.make_bom(cx));
        cx.run_until_parked();
        let rows = all(cx, "ListItem", "\"bom\"");
        assert!(rows.iter().any(|r| r.contains("R1")), "{rows:#?}");
        assert!(all(cx, "Button", "bom-copy").contains(&"Copy as text".to_string()));
        assert!(all(cx, "Button", "bom-save").contains(&"Save as CSV".to_string()));
        v.update_in(cx, |v, _, cx| v.copy_bom(cx));
        let copied = cx.update(|_, cx| cx.read_from_clipboard()).and_then(|c| c.text()).unwrap_or_default();
        assert!(copied.starts_with("board.kicad_sch: "), "{copied}");
        let out = dir.join("bom.csv");
        v.update_in(cx, |v, _, cx| v.keep_bom(&out, cx));
        assert!(std::fs::read_to_string(&out).is_ok_and(|t| t.starts_with("Qty,References,")));
        v.update_in(cx, |v, _, cx| {
            assert!(v.paper_run(&"place R at 127,127".parse::<Command>().unwrap(), cx));
        });
        cx.run_until_parked();
        assert!(all(cx, "ListItem", "\"bom\"").is_empty(), "the drawing is another one now");
        std::fs::remove_dir_all(&dir).ok();
    }

    /// The voltages of the drawing before a change stood on the changed drawing until the new ones came.
    #[gpui::test]
    fn an_edit_takes_the_voltages_of_the_drawing_before_away(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("voltage-ui-paper-rest-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("board.kicad_sch");
        std::fs::write(&file, include_str!("../../voltage/tests/data/simulate/board.kicad_sch")).unwrap();
        cx.update(|cx| quarter_kit::settings::init("Voltage", &[], cx));
        let (v, cx) = cx.add_window_view(|window, cx| Volt::new(None, window, cx));
        v.update_in(cx, |v, _, cx| v.open(&file, cx));
        cx.run_until_parked();
        v.update_in(cx, |v, _, cx| v.draw_on_copy(cx));
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
        assert!(v.read_with(cx, |v, _| v.paper.as_ref().is_some_and(|p| p.rest.is_some())), "worked out");
        v.update_in(cx, |v, _, cx| {
            assert!(v.paper_run(&"place R at 127,127".parse::<Command>().unwrap(), cx));
            assert!(v.paper.as_ref().is_some_and(|p| p.rest.is_none()));
        });
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Row 37 in the window: a part is picked, a footprint is typed, Return is pressed, and the line under the boxes says
    /// whether it is in the library with the pads that the symbol has pins for. The library is the project's own, made up here,
    /// so the test needs no KiCad and touches no setting.
    #[gpui::test(iterations = 10)]
    fn a_typed_footprint_is_held_against_the_library_of_the_project(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("voltage-ui-footprint-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("mine")).unwrap();
        let put = |name: &str, text: &str| std::fs::write(dir.join(name), text).unwrap();
        put("board.kicad_sch", include_str!("../../voltage/tests/data/simulate/board.kicad_sch"));
        put("fp-lib-table", "(fp_lib_table (lib (name \"Resistor_SMD\")(type \"KiCad\")(uri \"${KIPRJMOD}/mine\")(options \"\")(descr \"\")))");
        put("mine/R_0603_1608Metric.kicad_mod", "(footprint \"R_0603_1608Metric\" (pad \"1\" smd rect) (pad \"2\" smd rect))");
        put("mine/Diode.kicad_mod", "(footprint \"Diode\" (pad \"A\" smd rect) (pad \"K\" smd rect))");
        cx.update(|cx| quarter_kit::settings::init("Voltage", &[], cx));
        let (v, cx) = cx.add_window_view(|window, cx| Volt::new(None, window, cx));
        v.update_in(cx, |v, _, cx| v.open(&dir.join("board.kicad_sch"), cx));
        cx.run_until_parked();
        v.update_in(cx, |v, _, cx| v.draw_on_copy(cx));
        cx.run_until_parked();
        assert_eq!(line(cx), "", "nothing is picked");
        v.update_in(cx, |v, _, cx| {
            let p = v.paper.as_mut().expect("the copy is open");
            let id = p.things.iter().find(|t| t.name == "R1").unwrap().id.clone();
            p.picked = [id].into();
            v.paper_picked(cx);
        });
        assert_eq!(line(cx), "Footprint: PASS. Resistor_SMD:R_0603_1608Metric, pads 1, 2.");
        let mut type_in = |text: &str| {
            let i = v.read_with(cx, |v, _| v.paper.as_ref().unwrap().boxes.iter().find(|b| b.0 == "Footprint").unwrap().1.clone());
            i.update(cx, |i, cx| {
                i.set(text, cx);
                cx.emit(InputEvent::Enter { shift: false });
            });
            cx.run_until_parked();
            line(cx)
        };
        assert_eq!(type_in("Resistor_SMD:Diode"), "Footprint: FAIL. Resistor_SMD:Diode, no pad for pin 1, 2; its pads A, K have no pin.");
        assert_eq!(type_in("Resistor_SMD:R_1"), "Footprint: FAIL. the library Resistor_SMD has no footprint R_1.");
        assert!(type_in("Nowhere:R_1").starts_with("Footprint: Not checked. Nowhere:R_1. "));
        assert_eq!(type_in(""), "Footprint: FAIL. no footprint is assigned.");
        std::fs::remove_dir_all(&dir).ok();
    }
}
