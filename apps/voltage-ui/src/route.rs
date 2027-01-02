//! The tools of a board layout: a component is dragged, rotated or put on the other side, tracks and vias are drawn and deleted,
//! and the file is saved so that KiCad reads it. What a press does is decided by `voltage::board_edit`, the same as on the command
//! line; here are the pointer, the keys and the panel at the right. The picture is that of `crate::board`.

use std::collections::{BTreeSet, HashSet};
use std::path::Path;
use std::sync::Arc;

use gpui::{AnyElement, App, Context, Entity, Hsla, Role, SharedString, Window, div, prelude::*, px, relative};
use quarter_board::mine;
use quarter_kit::input::{Input, InputEvent};
use quarter_kit::plan::{Hands, PlanEvent};
use quarter_kit::{Kind, button, c, key_text, small_title};
use quarter_plan::{Shape, circle};
use quarter_shell::theme::Theme;
use voltage::board_edit::{Editor, STALE, State, Thing, look, snap};
use voltage::copper;
use voltage::pcb::{P, dist};

use crate::state::{ANOTHER, Volt};

/// The steps that a component and a corner go by, in mm.
const GRIDS: [(f64, &str); 5] = [(1., "1"), (0.5, "0.5"), (0.25, "0.25"), (0.1, "0.1"), (0.05, "0.05")];

/// A component that is dragged: from where, and where it would lie now.
struct Drag {
    foot: usize,
    from: P,
    to: P,
    moved: bool,
}

pub struct Edit {
    pub ed: Editor,
    /// The track tool is in hand.
    drawing: bool,
    /// The corners of the track that is drawn, and its net.
    way: Vec<P>,
    net: String,
    picked: BTreeSet<Thing>,
    drag: Option<Drag>,
    /// Where the pointer is, and how far a press may miss.
    pointer: (P, f64),
    layer: String,
    width: Entity<Input>,
    grid: usize,
    /// Place and angle of the component that is picked.
    boxes: Vec<(&'static str, Entity<Input>)>,
    /// What is not connected, and what touches. None while it is worked out.
    state: Option<State>,
    ticket: u64,
    /// The file, to see when KiCad saves it.
    pub watch: quarter_kit::disk::Watch,
    /// The board came back from an older file than the one on disk: the next save says so first.
    behind: bool,
}

impl Edit {
    pub fn new(ed: Editor, path: &Path, theme: &Theme, cx: &mut Context<Volt>) -> Edit {
        let start = format!("{}", ed.rules.width);
        let width = cx.new(|cx| {
            let mut i = Input::new("Width", theme.clone(), cx);
            i.set(&start, cx);
            i
        });
        cx.subscribe(&width, |s: &mut Volt, _, _: &InputEvent, cx| s.board_over(cx)).detach();
        let mut watch = quarter_kit::disk::Watch::default();
        watch.set(Some(path));
        let layer = ed.layers.first().cloned().unwrap_or_default();
        Edit { ed, drawing: false, way: vec![], net: String::new(), picked: BTreeSet::new(), drag: None, pointer: ((0., 0.), 0.), layer, width, grid: 2, boxes: vec![], state: None, ticket: 0, watch, behind: false }
    }

    pub fn dress(&self, t: &Theme, cx: &mut Context<Volt>) {
        for i in self.boxes.iter().map(|b| &b.1).chain([&self.width]) {
            i.update(cx, |i, _| i.theme = t.clone());
        }
    }

    /// The width that is typed, or that of the project.
    fn wide(&self, cx: &App) -> f64 {
        self.width.read(cx).text().trim().parse::<f64>().ok().filter(|w| *w >= 0.01 && *w <= 100.).unwrap_or(self.ed.rules.width)
    }

    /// Where the next press goes, and the copper that is there.
    fn aim(&self) -> (P, Option<String>) {
        let net = (!self.way.is_empty()).then_some(self.net.as_str());
        self.ed.catch(self.pointer.0, 2. * self.pointer.1, &self.layer, net, GRIDS[self.grid].0)
    }

    /// The way so far with the corner to this place.
    fn way_to(&self, to: P, wide: f64) -> Vec<P> {
        let mut way = self.way.clone();
        if let Some(last) = way.last().copied().filter(|l| dist(*l, to) > 1e-6) {
            way.extend(self.ed.bend(last, to, &self.layer, wide, &self.net).into_iter().skip(1));
        }
        way
    }

    fn hint(&self, key: &dyn Fn(&str) -> String) -> String {
        if self.drawing && self.way.is_empty() {
            return format!("Click a pad, a track or a via to start a track on {}. Esc ends.", self.layer);
        }
        if self.drawing {
            return format!("Click for a corner. Click a pad of the net to finish, or double-click to end here. {} goes to the next layer with a via. Esc cancels this track.", key("tool.via"));
        }
        match self.picked.first() {
            None => format!("Click a component, a track or a via. {} draws a track. Thin lines are connections that are still missing.", key("tool.track")),
            Some(Thing::Foot(_)) => format!("Drag to move, {} rotates. Tracks stay where they are.", key("edit.turn")),
            Some(_) => format!("{} deletes. Shift-click selects more.", key("edit.delete")),
        }
    }
}

fn f32s(points: &[P]) -> Vec<(f32, f32)> {
    points.iter().map(|p| (p.0 as f32, p.1 as f32)).collect()
}

/// A piece of copper to paint: its middle line or outline, and what goes around it.
fn painted(s: &copper::Shape) -> Vec<Shape> {
    let mut points = f32s(&s.points);
    let wide = 2. * s.radius as f32;
    if points.len() == 1 {
        return vec![Shape::Area(vec![circle(points[0], s.radius as f32)])];
    }
    let mut out = vec![];
    if s.closed {
        out.push(Shape::Area(vec![points.clone()]));
        points.push(points[0]);
    }
    if !s.closed || wide > 0. {
        out.push(Shape::Line { points, wide });
    }
    out
}

impl Volt {
    fn layout(&mut self) -> Option<&mut Edit> {
        self.bench.as_mut()?.edit.as_mut()
    }

    /// Whether a board has changes that are in no file.
    pub fn layout_dirty(&self) -> bool {
        self.bench.as_ref().and_then(|b| b.edit.as_ref()).is_some_and(|x| x.ed.doc().is_dirty())
    }

    /// The board that was just opened to be changed.
    pub(crate) fn layout_begins(&mut self, cx: &mut Context<Self>) {
        let Some(d) = self.bench.as_ref().filter(|b| b.edit.is_some()) else { return };
        d.view.update(cx, |v, _| v.hands = Hands::Pick);
        self.board_look(cx);
        self.bring_back_board(cx);
    }

    /// What was not saved last time in this board.
    fn bring_back_board(&mut self, cx: &mut Context<Self>) {
        let Some((file, title, was)) = self.bench.as_ref().and_then(|d| Some((d.path.clone(), d.title.clone(), d.edit.as_ref()?.ed.doc().seen().to_string()))) else { return };
        let Some(kept) = self.drafts.find(&file, &was) else { return };
        let Some(x) = self.layout() else { return };
        if x.ed.bring_back(&kept.text).is_err() {
            return self.say_unread(&file, &title, cx);
        }
        x.behind = kept.moved_on;
        self.board_changed(cx);
        let (told, good) = quarter_kit::drafts::said(&title, kept.moved_on);
        self.say(told, good, cx);
    }

    // ---------- saving

    pub(crate) fn board_save(&mut self, elsewhere: bool, cx: &mut Context<Self>) {
        let Some(path) = self.bench.as_ref().filter(|b| b.edit.is_some()).map(|b| b.path.clone()) else { return };
        if !elsewhere {
            return self.board_keep(&path, cx);
        }
        let dir = quarter_kit::save::dir(path.parent());
        let name = format!("{}-copy.kicad_pcb", path.file_stem().unwrap_or_default().to_string_lossy());
        let opened = self.opened;
        let rx = cx.prompt_for_new_path(&dir, Some(&name));
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(f))) = rx.await {
                let f = quarter_kit::save::with_extension(f, "kicad_pcb");
                quarter_kit::save::used(&f);
                this.update(cx, |s, cx| if s.opened == opened && s.layout().is_some() { s.board_keep(&f, cx) } else { s.say(ANOTHER, false, cx) }).ok();
            }
        })
        .detach();
    }

    pub(crate) fn board_keep(&mut self, f: &Path, cx: &mut Context<Self>) {
        let Some(d) = &mut self.bench else { return };
        let Some(x) = &mut d.edit else { return };
        if d.path == f && std::mem::take(&mut x.behind) {
            return self.say(quarter_kit::disk::CHANGED, false, cx);
        }
        let from = d.path.clone();
        match mine::hold(f).and_then(|_turn| x.ed.keep(f, Some(&from))) {
            Ok(notes) => {
                x.watch.set(Some(f));
                let stale = x.ed.stale().then(|| STALE.to_string());
                (d.path, d.title) = (f.into(), f.file_name().unwrap_or_default().to_string_lossy().into_owned());
                for file in [from.as_path(), f] {
                    self.drafts.done(file);
                }
                self.remember(f);
                self.say([format!("Saved {}.", f.display())].into_iter().chain(notes).chain(stale).collect::<Vec<_>>().join(" "), true, cx);
            }
            Err(e) => self.say(format!("Not saved: {}.", e.trim_end_matches('.')), false, cx),
        }
    }

    // ---------- changes

    /// The board is another one now: it is drawn again, and what is still open is worked out beside.
    fn board_changed(&mut self, cx: &mut Context<Self>) {
        let Some(d) = &mut self.bench else { return };
        let Some(x) = &mut d.edit else { return };
        if let Ok(b) = voltage::plan::read(x.ed.doc().text()) {
            d.nets = crate::board::nets(&b);
            let plan = b.plan.clone();
            d.board = Arc::new(b);
            d.view.update(cx, |v, cx| v.change(plan, cx));
        }
        // Tracks and vias have other numbers after a change.
        let feet = x.ed.pcb.feet.len();
        x.picked.retain(|t| matches!(t, Thing::Foot(i) if *i < feet));
        x.drag = None;
        self.board_look(cx);
    }

    /// Works out beside what is not connected and what touches.
    fn board_look(&mut self, cx: &mut Context<Self>) {
        let opened = self.opened;
        let Some(x) = self.layout() else { return };
        x.state = None;
        x.ticket += 1;
        let (ticket, pcb) = (x.ticket, x.ed.pcb.clone());
        let work = cx.background_spawn(async move { look(&pcb) });
        cx.spawn(async move |this, cx| {
            let state = work.await;
            this.update(cx, |s, cx| {
                if s.opened == opened && let Some(x) = s.layout().filter(|x| x.ticket == ticket) {
                    x.state = Some(state);
                    s.board_over(cx);
                }
            })
            .ok();
        })
        .detach();
        self.board_picked(cx);
    }

    /// Shows what a change came to: a mistake, or what to look at.
    fn board_done(&mut self, r: Result<Option<String>, String>, cx: &mut Context<Self>) -> bool {
        match r {
            Ok(note) => {
                self.notice = None;
                self.board_changed(cx);
                if let Some(n) = note {
                    self.say(format!("{}.", n.trim_end_matches('.')), false, cx);
                }
                true
            }
            Err(e) => {
                self.say(format!("Not done: {}.", e.trim_end_matches('.')), false, cx);
                self.board_over(cx);
                false
            }
        }
    }

    fn board_put(&mut self, i: usize, at: P, turn: f64, flips: bool, cx: &mut Context<Self>) {
        let Some(x) = self.layout() else { return };
        let r = x.ed.put(i, at, turn, flips).map(|_| None);
        self.board_done(r, cx);
    }

    /// Makes the boxes for the component that is picked.
    fn board_picked(&mut self, cx: &mut Context<Self>) {
        let theme = self.theme.clone();
        let Some(x) = self.layout() else { return };
        let one = match (x.picked.len(), x.picked.first()) {
            (1, Some(Thing::Foot(i))) => x.ed.pcb.feet.get(*i).map(|f| (*i, [f.at.0, f.at.1, f.turn])),
            _ => None,
        };
        x.boxes = one.into_iter().flat_map(|(i, v)| [("X (mm)", v[0]), ("Y (mm)", v[1]), ("Angle", v[2])].into_iter().enumerate().map(move |(k, (name, v))| (i, k, name, v))).map(|(foot, k, name, v)| {
            let input = cx.new(|cx| {
                let mut b = Input::new(name, theme.clone(), cx);
                b.set(&format!("{}", (v * 1e6).round() / 1e6), cx);
                b
            });
            cx.subscribe(&input, move |s: &mut Self, input, e, cx| if matches!(e, InputEvent::Enter { .. }) {
                let typed = input.read(cx).text().trim().replace(',', ".").parse::<f64>().ok().filter(|v| v.is_finite());
                let Some(v) = typed else { return s.say(format!("{name} is a number."), false, cx) };
                let Some(f) = s.layout().and_then(|x| x.ed.pcb.feet.get(foot)) else { return };
                let mut to = [f.at.0, f.at.1, f.turn];
                to[k] = v;
                s.board_put(foot, (to[0], to[1]), to[2], false, cx);
            }).detach();
            (name, input)
        }).collect();
        self.board_over(cx);
    }

    fn board_tool(&mut self, on: bool, cx: &mut Context<Self>) {
        let Some(d) = &mut self.bench else { return };
        let Some(x) = &mut d.edit else { return };
        (x.drawing, x.drag) = (on, None);
        x.way.clear();
        if on {
            x.picked.clear();
        }
        d.view.update(cx, |v, _| (v.hands, v.mine) = (if on { Hands::Tool } else { Hands::Pick }, false));
        self.board_picked(cx);
    }

    pub(crate) fn board_escape(&mut self, cx: &mut Context<Self>) {
        self.notice = None;
        let Some(d) = &mut self.bench else { return };
        let Some(x) = &mut d.edit else { return };
        if x.drag.take().is_some() {
            d.view.update(cx, |v, _| v.mine = false);
        } else if !x.way.is_empty() {
            x.way.clear();
        } else if x.drawing {
            return self.board_tool(false, cx);
        } else {
            x.picked.clear();
        }
        self.board_picked(cx);
    }

    /// Draws a way as a track, and is ready for the next one.
    fn board_draw(&mut self, way: &[P], cx: &mut Context<Self>) -> bool {
        let Some(x) = self.layout() else { return false };
        let wide = x.wide(cx);
        let r = x.ed.track(way, &x.layer, Some(wide));
        if r.is_ok() {
            x.way.clear();
        }
        self.board_done(r, cx)
    }

    /// A press of the track tool.
    fn board_press(&mut self, twice: bool, cx: &mut Context<Self>) {
        let Some(x) = self.layout() else { return };
        let wide = x.wide(cx);
        let (at, met) = x.aim();
        let Some(last) = x.way.last().copied() else {
            let net = x.ed.net_at(at, &x.layer).filter(|_| met.is_some()).map(String::from);
            return match net {
                Some(net) => {
                    (x.way, x.net) = (vec![at], net);
                    self.notice = None;
                    self.board_over(cx);
                }
                None => {
                    let text = format!("Start on a pad, a track or a via that has a net on {}.", x.layer);
                    self.say(text, false, cx);
                }
            };
        };
        if dist(last, at) < 1e-6 {
            // The second press of a double-click is at the corner that the first one made.
            if twice && x.way.len() > 1 {
                let way = x.way.clone();
                self.board_draw(&way, cx);
            }
            return;
        }
        let way = x.way_to(at, wide);
        if met.is_some() || twice {
            self.board_draw(&way, cx);
            return;
        }
        match x.ed.try_way(&way, &x.layer, wide, &x.net) {
            Ok(_) => {
                x.way = way;
                self.notice = None;
                self.board_over(cx);
            }
            Err(e) => self.say(format!("{e}."), false, cx),
        }
    }

    /// Goes on with another copper layer. In the middle of a track, with a via at the pointer where the copper there does not
    /// connect the two.
    fn board_layer(&mut self, to: &str, cx: &mut Context<Self>) {
        let Some(x) = self.layout() else { return };
        if x.layer == to {
            return;
        }
        if !x.way.is_empty() {
            let (at, net) = (x.aim().0, x.net.clone());
            let way = x.way_to(at, x.wide(cx));
            if way.len() > 1 && !self.board_draw(&way, cx) {
                return;
            }
            let Some(x) = self.layout() else { return };
            if x.ed.net_at(at, to) != Some(net.as_str()) {
                let r = x.ed.via(at);
                if !self.board_done(r, cx) {
                    return;
                }
            }
            if let Some(x) = self.layout() {
                (x.way, x.net) = (vec![at], net);
            }
        }
        let Some(d) = &mut self.bench else { return };
        if let Some(x) = &mut d.edit {
            x.layer = to.into();
        }
        // What is drawn on is seen.
        d.view.update(cx, |v, cx| if let Some(n) = v.plan.layers.iter().position(|l| l.name == to && !l.on) { v.layer(n, true, cx) });
        self.board_over(cx);
    }

    pub(crate) fn board_command(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(d) = &mut self.bench else { return };
        let view = d.view.clone();
        let Some(x) = &mut d.edit else { return };
        let foot = x.picked.iter().find_map(|t| if let Thing::Foot(i) = t { x.ed.pcb.feet.get(*i).map(|f| (*i, f.at, f.turn)) } else { None });
        match id {
            "file.save" => self.board_save(false, cx),
            "file.save-as" => self.board_save(true, cx),
            "edit.undo" | "edit.redo" => {
                x.way.clear();
                if if id == "edit.undo" { x.ed.undo() } else { x.ed.redo() } {
                    self.board_changed(cx);
                }
            }
            "edit.turn" | "edit.side" => match foot {
                Some((i, at, turn)) if id == "edit.turn" => self.board_put(i, at, turn + 90., false, cx),
                Some((i, at, turn)) => self.board_put(i, at, -turn, true, cx),
                None => self.say("Click a component first.", false, cx),
            },
            "edit.delete" if !x.picked.is_empty() => {
                let what = std::mem::take(&mut x.picked);
                let r = x.ed.delete(&what).map(|()| None);
                if r.is_err() {
                    x.picked = what;
                }
                self.board_done(r, cx);
            }
            "tool.track" => {
                let on = !x.drawing;
                self.board_tool(on, cx);
            }
            "tool.via" => {
                let at = x.ed.layers.iter().position(|l| *l == x.layer).unwrap_or(0);
                if let Some(to) = x.ed.layers.get((at + 1) % x.ed.layers.len().max(1)).cloned() {
                    self.board_layer(&to, cx);
                }
            }
            "view.fit" => view.update(cx, |v, cx| v.fit(cx)),
            "view.in" | "view.out" => view.update(cx, |v, cx| v.zoom(if id == "view.in" { 1.25 } else { 0.8 }, cx)),
            _ => {}
        }
        cx.notify();
    }

    // ---------- the pointer

    pub(crate) fn board_hand(&mut self, e: &PlanEvent, cx: &mut Context<Self>) {
        cx.notify();
        let Some(d) = &mut self.bench else { return };
        let view = d.view.clone();
        let Some(x) = &mut d.edit else { return };
        let mm = |p: (f32, f32)| (f64::from(p.0), f64::from(p.1));
        match *e {
            PlanEvent::Picked => {}
            PlanEvent::Down { at, near, twice, shift } => {
                x.pointer = (mm(at), f64::from(near));
                if x.drawing {
                    return self.board_press(twice, cx);
                }
                let seen: HashSet<String> = view.read(cx).plan.layers.iter().filter(|l| l.on).map(|l| l.name.clone()).collect();
                let hit = x.ed.under(mm(at), f64::from(near), &|l| seen.contains(l));
                match hit {
                    Some(t @ (Thing::Track(_) | Thing::Via(_))) if shift => {
                        x.picked.retain(|p| !matches!(p, Thing::Foot(_)));
                        if !x.picked.remove(&t) {
                            x.picked.insert(t);
                        }
                    }
                    Some(t) => x.picked = [t].into(),
                    None if shift => {}
                    None => x.picked.clear(),
                }
                if let Some(Thing::Foot(foot)) = hit {
                    x.drag = Some(Drag { foot, from: mm(at), to: x.ed.pcb.feet[foot].at, moved: false });
                    view.update(cx, |v, _| v.mine = true);
                }
                self.board_picked(cx);
            }
            PlanEvent::Moved { at, near } => {
                x.pointer = (mm(at), f64::from(near));
                if let Some(g) = &mut x.drag {
                    let (f, p) = (x.ed.pcb.feet[g.foot].at, mm(at));
                    (g.to, g.moved) = (snap((f.0 + p.0 - g.from.0, f.1 + p.1 - g.from.1), GRIDS[x.grid].0), true);
                }
                self.board_over(cx);
            }
            PlanEvent::Up { .. } => {
                if let Some(g) = x.drag.take().filter(|g| g.moved) {
                    let turn = x.ed.pcb.feet[g.foot].turn;
                    self.board_put(g.foot, g.to, turn, false, cx);
                }
                self.board_over(cx);
            }
        }
    }

    /// What is painted over the picture: missing connections, what is picked, and what the next press does.
    pub(crate) fn board_over(&mut self, cx: &mut Context<Self>) {
        let t = self.theme.clone();
        let Some(d) = &self.bench else { return };
        let Some(x) = &d.edit else { return };
        let (b, wide) = (&x.ed.pcb, x.wide(cx));
        let (pick, air, bad) = (c(t.action), c(t.ink_2).opacity(0.75), c(t.removed_ink));
        let mut over: Vec<(Shape, Hsla)> = vec![];
        // How far a component is dragged now.
        let gone = |foot: Option<usize>| match &x.drag {
            Some(g) if foot == Some(g.foot) => (g.to.0 - b.feet[g.foot].at.0, g.to.1 - b.feet[g.foot].at.1),
            _ => (0., 0.),
        };
        let line = |points: &[P], wide: f64| Shape::Line { points: f32s(points), wide: wide as f32 };
        if let Some(s) = &x.state {
            for a in s.airs.iter().take(3000) {
                let ends = [&a.from, &a.to].map(|e| (e.at.0 + gone(e.foot).0, e.at.1 + gone(e.foot).1));
                over.push((line(&ends, 0.), air));
            }
            over.extend(s.shorts.iter().take(500).map(|s| (Shape::Area(vec![circle((s.1.0 as f32, s.1.1 as f32), 0.5)]), bad.opacity(0.5))));
        }
        for thing in &x.picked {
            match thing {
                Thing::Foot(i) => {
                    let (r, by) = (x.ed.rooms[*i], gone(Some(*i)));
                    let mut box_: Vec<P> = [r.0, (r.1.0, r.0.1), r.1, (r.0.0, r.1.1)].iter().map(|p| (p.0 + by.0, p.1 + by.1)).collect();
                    over.push((Shape::Area(vec![f32s(&box_)]), pick.opacity(0.14)));
                    box_.push(box_[0]);
                    over.push((line(&box_, 0.), pick));
                }
                Thing::Track(i) => over.extend(b.tracks.get(*i).into_iter().flat_map(|t| painted(&copper::track(t))).map(|s| (s, pick))),
                Thing::Via(i) => over.extend(b.rings.get(*i).map(|v| (Shape::Area(vec![circle((v.1.0 as f32, v.1.1 as f32), v.2 as f32 / 2.)]), pick))),
            }
        }
        if let Some(g) = x.drag.as_ref().filter(|g| g.moved) {
            over.extend(x.ed.ghost(g.foot, g.to, b.feet[g.foot].turn).iter().flat_map(painted).map(|s| (s, pick.opacity(0.7))));
        }
        if x.drawing {
            let (at, met) = x.aim();
            let way = x.way_to(at, wide);
            if way.len() > 1 {
                let ink = if x.ed.try_way(&way, &x.layer, wide, &x.net).is_err() { bad } else { pick };
                over.push((line(&way, wide), ink.opacity(0.8)));
            }
            over.push((Shape::Area(vec![circle((at.0 as f32, at.1 as f32), (2. * x.pointer.1).max(0.01) as f32 * if met.is_some() { 0.9 } else { 0.5 })]), pick.opacity(0.35)));
        }
        d.view.update(cx, |v, cx| {
            v.over = over;
            cx.notify();
        });
        cx.notify();
    }

    // ---------- the page

    pub(crate) fn board_tools(&self, x: &Edit, cx: &Context<Self>) -> gpui::Div {
        let t = &self.theme;
        let tool = |id: &'static str, name: &'static str, text: &str, on: bool| quarter_kit::pieces::tool(t, id, name, self.tip(text, id, cx), on, cx.listener(move |s, _, w: &mut Window, cx| s.command(id, w, cx))).into_any_element();
        quarter_kit::pieces::tool_pill(t, vec![
            vec![tool("edit.undo", "undo-2", "Undo", false), tool("edit.redo", "redo-2", "Redo", false)],
            vec![tool("tool.track", "wire", "Draw track", x.drawing), tool("tool.via", "layers", "Next copper layer, with a via while a track is drawn", false)],
            vec![tool("edit.turn", "rotate-ccw", "Rotate", false), tool("edit.side", "columns-2", "Put on the other side of the board", false), tool("edit.delete", "trash", "Delete track or via", false)],
            vec![tool("view.fit", "maximize", "Zoom to fit", false)],
        ])
    }

    /// The panel at the right, before what [`Volt::board_page`] says of what was pressed.
    pub(crate) fn layout_side(&self, x: &Edit, cx: &Context<Self>) -> Vec<AnyElement> {
        let t = &self.theme;
        let note = |s: String| div().text_size(px(quarter_kit::scale::LABEL)).text_color(c(t.ink_3)).line_height(relative(1.4)).child(s);
        let field = |name: &'static str, i: &Entity<Input>| div().flex().items_center().gap_2().child(div().flex_none().w(px(70.)).text_color(c(t.ink_3)).child(name)).child(div().flex_1().min_w_0().h(px(28.)).px_2().flex().items_center().rounded_md().bg(c(t.surface_hover)).child(i.clone()));
        let mut out: Vec<AnyElement> = vec![];
        out.push(note(x.hint(&|id| key_text(&self.key_of(id, cx)))).into_any_element());
        if !x.boxes.is_empty() {
            out.push(div().pt_2().child(small_title(t, "Position")).into_any_element());
            out.extend(x.boxes.iter().map(|(name, i)| field(name, i).into_any_element()));
            out.push(note("Press Return to apply.".into()).into_any_element());
        }
        let copper: Vec<&Thing> = x.picked.iter().filter(|p| !matches!(p, Thing::Foot(_))).collect();
        if let [Thing::Track(i)] = copper[..] && let Some(k) = x.ed.pcb.tracks.get(*i) {
            out.push(note(format!("Track of {} on {}, {} mm wide, {:.2} mm long.", k.net, k.layer, k.width, k.length())).into_any_element());
        } else if !copper.is_empty() {
            out.push(note(format!("{} tracks and vias selected.", copper.len())).into_any_element());
        }
        out.push(div().pt_2().child(small_title(t, "New tracks")).into_any_element());
        out.push(div().flex().flex_wrap().gap_1().children(x.ed.layers.iter().map(|l| {
            let to = l.clone();
            quarter_kit::pieces::chip(t, SharedString::from(format!("draw on {l}")), l.clone(), *l == x.layer).on_click(cx.listener(move |s, _, _, cx| s.board_layer(&to, cx)))
        })).into_any_element());
        out.push(field("Width (mm)", &x.width).into_any_element());
        out.push(div().pt_2().child(small_title(t, "Grid (mm)")).into_any_element());
        out.push(div().flex().flex_wrap().gap_1().children(GRIDS.iter().enumerate().map(|(n, g)| {
            quarter_kit::pieces::chip(t, ("grid", n), g.1, n == x.grid).on_click(cx.listener(move |s, _, _, cx| {
                if let Some(x) = s.layout() {
                    x.grid = n;
                }
                s.board_over(cx);
            }))
        })).into_any_element());

        let row = |id: &'static str, n: usize, text: String, ink: &str, at: Option<P>| {
            quarter_kit::reach(t, div().id((id, n))).role(Role::ListItem).aria_label(SharedString::from(text.clone())).flex_none().px_1p5().py(px(2.)).rounded_md().text_size(px(quarter_kit::scale::LABEL)).text_color(c(ink)).cursor_pointer().hover(|h| h.bg(c(t.surface_hover))).child(text)
                .on_click(cx.listener(move |s, _, _, cx| if let (Some(at), Some(d)) = (at, &s.bench) {
                    d.view.update(cx, |v, cx| v.go((at.0 as f32, at.1 as f32), cx));
                }))
                .into_any_element()
        };
        match &x.state {
            None => out.push(note("Looking for missing connections…".into()).into_any_element()),
            Some(s) => {
                out.extend(s.unsure.iter().enumerate().map(|(n, u)| note(u.clone()).id(("board-unsure", n)).debug_selector(move || format!("board-unsure {n}")).role(Role::ListItem).aria_label(SharedString::from(u.clone())).into_any_element()));
                if !s.shorts.is_empty() {
                    out.push(div().pt_2().child(small_title(t, format!("Short circuits: {}", s.shorts.len()))).into_any_element());
                    out.extend(s.shorts.iter().take(100).enumerate().map(|(n, x)| row("short", n, x.0.clone(), t.removed_ink, Some(x.1))));
                }
                if !s.overlaps.is_empty() {
                    out.push(div().pt_2().child(small_title(t, format!("Components on each other: {}", s.overlaps.len()))).into_any_element());
                    out.extend(s.overlaps.iter().take(100).enumerate().map(|(n, x)| row("overlap", n, x.clone(), t.changed_ink, None)));
                }
                out.push(div().pt_2().child(small_title(t, format!("Not connected: {}", s.airs.len()))).into_any_element());
                out.extend(s.airs.iter().take(200).enumerate().map(|(n, a)| row("air", n, a.text(), t.ink_2, Some(((a.from.at.0 + a.to.at.0) / 2., (a.from.at.1 + a.to.at.1) / 2.)))));
                if s.airs.len() > 200 {
                    out.push(note("Showing the first 200.".into()).into_any_element());
                }
            }
        }
        if x.ed.stale() {
            out.push(note(STALE.into()).id("board-stale").role(Role::ListItem).aria_label(STALE).into_any_element());
        }
        out.push(note("Run KiCad's DRC before you order: it has more checks.".into()).into_any_element());
        let (past, next) = x.ed.doc().steps();
        if !past.is_empty() || !next.is_empty() {
            let now = past.len();
            let all: Vec<(usize, String)> = past.iter().chain(&next).enumerate().map(|(i, s)| (i + 1, s.to_string())).collect();
            out.push(div().pt_2().child(small_title(t, "History")).into_any_element());
            out.extend(all.into_iter().rev().take(100).chain([(0, "As opened".to_string())]).map(|(i, s)| {
                quarter_kit::reach(t, div().id(("board-step", i))).role(Role::Button).aria_label(SharedString::from(s.clone())).aria_selected(i == now).flex_none().px_1p5().py(px(2.)).rounded_md().cursor_pointer().truncate().font_family(t.font_mono).text_size(px(quarter_kit::scale::NOTE)).text_color(c(if i > now { t.ink_3 } else { t.ink_2 })).when(i == now, |d| d.bg(c(t.surface_selected))).hover(|h| h.bg(c(t.surface_hover))).child(s)
                    .on_click(cx.listener(move |s, _, _, cx| if s.layout().is_some_and(|x| x.ed.go_to(i)) {
                        s.board_changed(cx);
                    }))
                    .into_any_element()
            }));
        }
        out.push(div().py_2().child(button(t, "board-save-copy", "Save a copy…", Some("copy"), Kind::Quiet, cx.listener(|s, _, _, cx| s.board_save(true, cx)))).into_any_element());
        out
    }

    /// The example board, in a folder of its own in the temporary folder.
    pub fn open_layout_sample(&mut self, cx: &mut Context<Self>) {
        match voltage::board_edit::put_sample(&std::env::temp_dir().join("quarter-voltage-example")) {
            Ok(_) if self.ask_before_leaving(cx, |s, cx| s.open_layout_sample(cx)) => {}
            Ok(f) => self.open_board(&f, cx),
            Err(e) => self.say(e, false, cx),
        }
    }
}

#[cfg(test)]
mod window_tests {
    use super::*;
    use gpui::{Modifiers, MouseButton, VisualTestContext};
    use std::path::PathBuf;

    fn open<'a>(tag: &str, cx: &'a mut gpui::TestAppContext) -> (PathBuf, Entity<Volt>, &'a mut VisualTestContext) {
        let dir = std::env::temp_dir().join(format!("voltage-ui-route-{tag}-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        let file = voltage::board_edit::put_sample(&dir).unwrap();
        cx.update(|cx| quarter_kit::settings::init("Voltage", &[], cx));
        let (v, cx) = cx.add_window_view(|window, cx| Volt::new(None, window, cx));
        v.update_in(cx, |v, _, cx| v.open(&file, cx));
        cx.run_until_parked();
        assert!(v.read_with(cx, |v, _| v.bench.as_ref().is_some_and(|b| b.edit.is_some())), "the board is open to be changed");
        (file, v, cx)
    }

    /// Where a place of the board is in the window.
    fn at(v: &Entity<Volt>, cx: &mut VisualTestContext, p: (f32, f32)) -> gpui::Point<gpui::Pixels> {
        v.read_with(cx, |v, cx| v.bench.as_ref().unwrap().view.read(cx).on_screen(p))
    }

    fn click(v: &Entity<Volt>, cx: &mut VisualTestContext, p: (f32, f32)) {
        let q = at(v, cx, p);
        cx.simulate_mouse_move(q, None::<MouseButton>, Modifiers::none());
        cx.simulate_click(q, Modifiers::none());
        cx.run_until_parked();
    }

    fn open_nets(v: &Entity<Volt>, cx: &mut VisualTestContext) -> usize {
        v.read_with(cx, |v, _| v.bench.as_ref().unwrap().edit.as_ref().unwrap().state.as_ref().expect("it is worked out").airs.len())
    }

    fn command(v: &Entity<Volt>, cx: &mut VisualTestContext, id: &str) {
        v.update_in(cx, |v, w, cx| v.command(id, w, cx));
        cx.run_until_parked();
    }

    /// The whole job: the example is opened, a resistor is dragged and rotated, a track is drawn with the pointer from pad to pad,
    /// one is deleted, a step is undone, and the file is saved and read again.
    #[gpui::test]
    fn a_board_is_moved_routed_and_saved_with_the_pointer(cx: &mut gpui::TestAppContext) {
        let (file, v, cx) = open("whole", cx);
        assert_eq!(open_nets(&v, cx), 12);
        // R3 stands at 124, 110. It is dragged by its middle, 2 mm down.
        let (from, to) = (at(&v, cx, (124., 110.)), at(&v, cx, (124., 112.)));
        cx.simulate_mouse_move(from, None::<MouseButton>, Modifiers::none());
        cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
        cx.run_until_parked();
        cx.simulate_mouse_move(to, Some(MouseButton::Left), Modifiers::none());
        cx.run_until_parked();
        cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
        cx.run_until_parked();
        let r3 = |v: &Entity<Volt>, cx: &mut VisualTestContext| v.read_with(cx, |v, _| v.bench.as_ref().unwrap().edit.as_ref().unwrap().ed.pcb.feet.iter().find(|f| f.reference == "R3").map(|f| (f.at, f.turn)).unwrap());
        assert_eq!(r3(&v, cx), ((124., 112.), 90.));
        command(&v, cx, "edit.turn");
        assert_eq!(r3(&v, cx), ((124., 112.), 180.));
        command(&v, cx, "edit.undo");
        // SDA: from the header to R2. Both presses are a little beside the middle of the pad.
        command(&v, cx, "tool.track");
        click(&v, cx, (131.1, 106.6));
        click(&v, cx, (124.1, 103.1));
        let tracks = |v: &Entity<Volt>, cx: &mut VisualTestContext| v.read_with(cx, |v, _| { let b = v.bench.as_ref().unwrap(); let p = &b.edit.as_ref().unwrap().ed.pcb; (p.tracks.len(), p.tracks.iter().filter(|t| t.net == "/SDA").count()) });
        assert_eq!(tracks(&v, cx), (8, 2), "{:?}", v.read_with(cx, |v, _| v.notice.clone()));
        assert_eq!(open_nets(&v, cx), 11);
        v.update(cx, |v, cx| v.board_escape(cx));
        // The LED track lies between R1 and D1.
        click(&v, cx, (113., 113.));
        command(&v, cx, "edit.delete");
        assert_eq!(tracks(&v, cx), (7, 2));
        assert_eq!(open_nets(&v, cx), 12);
        assert!(v.read_with(cx, |v, cx| v.close_question(cx)).is_some_and(|q| q.contains("board layout")), "it is asked about before it is let go");
        command(&v, cx, "file.save");
        assert!(v.read_with(cx, |v, cx| v.close_question(cx)).is_none(), "{:?}", v.read_with(cx, |v, _| v.notice.clone()));
        let saved = voltage::pcb::load(&file).unwrap();
        assert_eq!((saved.tracks.len(), saved.feet.iter().find(|f| f.reference == "R3").unwrap().at), (7, (124., 112.)));
        assert_eq!(std::fs::read_to_string(file.with_extension("kicad_pcb.before")).unwrap(), voltage::board_edit::SAMPLE);
        std::fs::remove_dir_all(file.parent().unwrap().parent().unwrap()).ok();
    }

    /// A track that begins on the front goes on at the back, with a via between, and both are one connection.
    #[gpui::test]
    fn a_track_changes_its_layer_with_a_via(cx: &mut gpui::TestAppContext) {
        let (file, v, cx) = open("via", cx);
        command(&v, cx, "tool.track");
        // GND of the regulator, up to a free place, and then on the back to the via of C1.
        click(&v, cx, (113.0625, 104.05));
        let q = at(&v, cx, (112., 102.));
        cx.simulate_mouse_move(q, None::<MouseButton>, Modifiers::none());
        cx.run_until_parked();
        command(&v, cx, "tool.via");
        assert_eq!(v.read_with(cx, |v, _| v.bench.as_ref().unwrap().edit.as_ref().unwrap().layer.clone()), "B.Cu", "{:?}", v.read_with(cx, |v, _| v.notice.clone()));
        click(&v, cx, (109., 108.));
        assert_eq!(open_nets(&v, cx), 11);
        let made = v.read_with(cx, |v, _| { let p = &v.bench.as_ref().unwrap().edit.as_ref().unwrap().ed.pcb; (p.vias.len(), p.tracks.iter().filter(|t| t.net == "GND" && t.layer == "B.Cu").count()) });
        assert_eq!(made.0, 2);
        assert!(made.1 > 2, "{made:?}");
        std::fs::remove_dir_all(file.parent().unwrap().parent().unwrap()).ok();
    }

    /// A press that would make a short circuit draws nothing and says why. A press on nothing starts nothing.
    #[gpui::test]
    fn a_short_circuit_is_refused_in_the_window(cx: &mut gpui::TestAppContext) {
        let (file, v, cx) = open("short", cx);
        command(&v, cx, "tool.track");
        click(&v, cx, (102., 98.));
        let said = |v: &Entity<Volt>, cx: &mut VisualTestContext| v.read_with(cx, |v, _| v.notice.clone().unwrap_or_default().0);
        assert!(said(&v, cx).contains("Start on a pad"), "{}", said(&v, cx));
        click(&v, cx, (109.05, 113.));
        click(&v, cx, (113., 113.));
        assert!(said(&v, cx).contains("would touch"), "{}", said(&v, cx));
        assert!(!v.read_with(cx, |v, _| v.layout_dirty()));
        // Escape lets the track go, and then the tool.
        v.update(cx, |v, cx| {
            v.board_escape(cx);
            v.board_escape(cx);
        });
        assert!(v.read_with(cx, |v, _| { let x = v.bench.as_ref().unwrap().edit.as_ref().unwrap(); !x.drawing && x.way.is_empty() }));
        std::fs::remove_dir_all(file.parent().unwrap().parent().unwrap()).ok();
    }

    /// What the lists in the panel do not know is there with the pad and the place of the via.
    #[gpui::test]
    fn what_is_not_understood_on_a_board_is_said(cx: &mut gpui::TestAppContext) {
        let (file, v, cx) = open("unsure", cx);
        let said = |v: &Entity<Volt>, cx: &mut VisualTestContext| v.read_with(cx, |v, _| v.bench.as_ref().unwrap().edit.as_ref().unwrap().state.as_ref().expect("it is worked out").unsure.join(" "));
        assert_eq!(said(&v, cx), "");
        assert!(cx.debug_bounds("board-unsure 0").is_none(), "there is nothing to say of the example");
        let odd = file.with_file_name("odd.kicad_pcb");
        std::fs::write(&odd, voltage::board_edit::SAMPLE.replacen("(pad \"1\" thru_hole rect", "(pad \"1\" thru_hole trapezoid", 1).replacen("\t(via\n", "\t(via blind\n", 1)).unwrap();
        v.update_in(cx, |v, _, cx| v.open(&odd, cx));
        cx.run_until_parked();
        let text = said(&v, cx);
        assert!(text.contains("J1 pad 1") && text.contains("109,108"), "{text}");
        // One line in the panel for the pad and one for the via.
        for line in ["board-unsure 0", "board-unsure 1"] {
            assert!(cx.debug_bounds(line).is_some_and(|b| b.size.height > px(0.)), "{line} is not drawn");
        }
        std::fs::remove_dir_all(file.parent().unwrap().parent().unwrap()).ok();
    }

    /// "Don't save" lets the board go, and the file is what it was.
    #[gpui::test]
    fn a_board_that_is_not_saved_is_let_go_only_when_asked(cx: &mut gpui::TestAppContext) {
        let (file, v, cx) = open("leave", cx);
        v.update(cx, |v, cx| {
            v.board_put(1, (110., 106.), -90., false, cx);
            assert!(v.layout_dirty() && !v.may_leave(cx));
            v.left_by(1, |_, _| {}, cx);
            assert!(v.home && v.bench.is_none() && v.close_question(cx).is_none());
        });
        assert_eq!(std::fs::read_to_string(&file).unwrap(), voltage::board_edit::SAMPLE);
        std::fs::remove_dir_all(file.parent().unwrap().parent().unwrap()).ok();
    }
}
