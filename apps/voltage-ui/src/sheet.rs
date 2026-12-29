//! The sheet: drawing it, and what the mouse does on it.

use gpui::{
    App, Bounds, Context, CursorStyle, Hsla, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PathBuilder, Pixels, Point as P, ScrollDelta, ScrollWheelEvent, Stateful, TextAlign, TextRun, Window, canvas, div, fill, font, point, prelude::*, px, size,
};
use quarter_kit::c;
use quarter_kit::chart::si;
use quarter_kit::input::{Input, InputEvent};
use quarter_schematic::{Item, Placed, Point, Shape, Sheet, Turn, symbol};
use quarter_shell::theme::Theme;
use voltage::desk::snap;

use crate::state::{Below, Drag, Tool, Volt};

/// Where the sheet is on the screen.
#[derive(Clone, Copy)]
pub struct Eye {
    pub zoom: f32,
    pub origin: P<Pixels>,
}

impl Eye {
    pub fn at(&self, (x, y): (f32, f32)) -> P<Pixels> {
        point(self.origin.x + px(x * self.zoom), self.origin.y + px(y * self.zoom))
    }

    pub fn back(&self, p: P<Pixels>) -> (f32, f32) {
        (f32::from(p.x - self.origin.x) / self.zoom, f32::from(p.y - self.origin.y) / self.zoom)
    }
}

pub struct Inks {
    pub part: Hsla,
    pub wire: Hsla,
    pub word: Hsla,
    pub soft: Hsla,
    pub picked: Hsla,
    pub wrong: Hsla,
}

impl Inks {
    pub fn of(t: &Theme) -> Inks {
        Inks { part: c(t.ink), wire: quarter_kit::palette::wire(t), word: c(t.ink), soft: c(t.ink_3), picked: c(t.action), wrong: c(t.removed_ink) }
    }
}

fn f(p: Point) -> (f32, f32) {
    (p.0 as f32, p.1 as f32)
}

pub fn stroke(w: &mut Window, e: &Eye, points: &[(f32, f32)], ink: Hsla, wide: f32) {
    let Some(first) = points.first() else { return };
    let mut p = PathBuilder::stroke(px((wide * e.zoom.clamp(0.55, 1.8)).max(0.8)));
    p.move_to(e.at(*first));
    points[1..].iter().for_each(|q| p.line_to(e.at(*q)));
    if let Ok(path) = p.build() {
        w.paint_path(path, ink);
    }
}

fn solid(w: &mut Window, e: &Eye, points: &[(f32, f32)], ink: Hsla) {
    let mut p = PathBuilder::fill();
    p.add_polygon(&points.iter().map(|q| e.at(*q)).collect::<Vec<_>>(), true);
    if let Ok(path) = p.build() {
        w.paint_path(path, ink);
    }
}

fn round(r: f32) -> Vec<(f32, f32)> {
    (0..=40).map(|i| (i as f32 * std::f32::consts::TAU / 40.).sin_cos()).map(|(s, c)| (r * c, r * s)).collect()
}

/// Words on the sheet. They keep a size that can be read when the sheet is small.
#[allow(clippy::too_many_arguments)]
pub fn words(w: &mut Window, cx: &mut App, t: &Theme, at: P<Pixels>, s: &str, big: f32, ink: Hsla, align: TextAlign, back: Option<Hsla>) -> Pixels {
    if s.is_empty() {
        return px(0.);
    }
    let run = TextRun { len: s.len(), font: font(t.font_ui), color: ink, background_color: None, underline: None, strikethrough: None };
    let l = w.text_system().shape_line(s.to_string().into(), px(big), &[run], None);
    let x = match align {
        TextAlign::Center => at.x - l.width / 2.,
        TextAlign::Right => at.x - l.width,
        _ => at.x,
    };
    if let Some(b) = back {
        w.paint_quad(fill(Bounds::new(point(x - px(voltage::foot::LABEL.1), at.y - px(1.)), size(l.width + px(2. * voltage::foot::LABEL.1), px(big + 6.))), b).corner_radii(px(5.)));
    }
    let width = l.width;
    l.paint(point(x, at.y), px(big + 4.), TextAlign::Left, None, w, cx).ok();
    width
}

pub fn part(w: &mut Window, cx: &mut App, t: &Theme, e: &Eye, p: &Placed, ink: Hsla) {
    let place = |q: (f32, f32)| {
        let (x, y) = p.turn.apply(q);
        (p.at.0 as f32 + x, p.at.1 as f32 + y)
    };
    let Some(s) = symbol(&p.symbol) else {
        // A part we do not know: a box with its name, so nothing on the sheet is hidden.
        stroke(w, e, &[place((-32., 0.)), place((32., 0.)), place((32., 64.)), place((-32., 64.)), place((-32., 0.))], ink, 1.6);
        words(w, cx, t, e.at(place((0., 26.))), p.symbol.rsplit(['\\', '/']).next().unwrap_or_default(), (11. * e.zoom).clamp(8., 16.), ink, TextAlign::Center, None);
        return;
    };
    for x in s.shapes {
        match x {
            Shape::Line(v) => stroke(w, e, &v.iter().map(|q| place(*q)).collect::<Vec<_>>(), ink, 1.7),
            Shape::Solid(v) => solid(w, e, &v.iter().map(|q| place(*q)).collect::<Vec<_>>(), ink),
            Shape::Circle(m, r) => stroke(w, e, &round(*r).into_iter().map(|(x, y)| place((m.0 + x, m.1 + y))).collect::<Vec<_>>(), ink, 1.7),
            Shape::Word(m, word) => {
                let big = (15. * e.zoom).clamp(6., 30.);
                let at = e.at(place(*m));
                words(w, cx, t, point(at.x, at.y - px((big + 4.) / 2.)), word, big, ink, TextAlign::Center, None);
            }
        }
    }
}

/// A source's name is short; its waveform may be long.
fn short(v: &str) -> String {
    if v.chars().count() > 30 { v.chars().take(28).collect::<String>() + "…" } else { v.to_string() }
}

/// "10k" in ohms is "10 kΩ", as it is written on paper.
fn with_unit(v: &str, unit: &str) -> String {
    let cut = v.find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-')).unwrap_or(v.len());
    let prefix = match &v[cut..] {
        "" | "k" | "n" | "p" | "f" | "m" | "G" => &v[cut..],
        "K" => "k",
        "u" | "µ" => "µ",
        "Meg" | "meg" => "M",
        _ => return v.into(),
    };
    if unit.is_empty() || cut == 0 { v.into() } else { format!("{} {prefix}{unit}", &v[..cut]) }
}

pub fn part_words(w: &mut Window, cx: &mut App, t: &Theme, e: &Eye, p: &Placed, ink: &Inks) {
    let (l, top, r, b) = p.bounds();
    let big = (12.5 * e.zoom).clamp(9., 22.);
    let value = [p.value(), p.get("Value2")].into_iter().filter(|v| !v.is_empty()).map(short).collect::<Vec<_>>().join(" ");
    let unit = symbol(&p.symbol).map_or("", |s| s.unit);
    let value = with_unit(&value, unit);
    let long = p.turn.quarters % 2 == 1 && symbol(&p.symbol).is_some_and(|s| s.pins.len() == 2);
    if long {
        let m = (l + r) as f32 / 2.;
        let at = e.at((m, top as f32));
        words(w, cx, t, point(at.x, at.y - px(big + 8.)), &format!("{}  {value}", p.name()), big, ink.word, TextAlign::Center, None);
    } else {
        let at = e.at((r as f32 + 5., (top + b) as f32 / 2.));
        words(w, cx, t, point(at.x, at.y - px(big + 5.)), p.name(), big, ink.word, TextAlign::Left, None);
        words(w, cx, t, point(at.x, at.y + px(1.)), &value, big, ink.soft, TextAlign::Left, None);
    }
}

/// Whether the note of an example says something of a circuit that is not there any more.
pub fn note_out_of_date(changed: bool, note: Option<&str>, text: &str, command: bool) -> bool {
    !command && changed && note == Some(text)
}

pub fn flag(w: &mut Window, cx: &mut App, t: &Theme, e: &Eye, at: Point, name: &str, ink: Hsla) {
    let (x, y) = f(at);
    if name == "0" {
        stroke(w, e, &[(x, y), (x, y + 8.)], ink, 1.7);
        for (half, down) in [(14., 8.), (9., 13.), (4., 18.)] {
            stroke(w, e, &[(x - half, y + down), (x + half, y + down)], ink, 1.7);
        }
        return;
    }
    let big = (12. * e.zoom).clamp(9., 20.);
    let p = e.at((x, y));
    words(w, cx, t, point(p.x, p.y - px(big + 11.)), name, big, ink, TextAlign::Center, Some(ink.opacity(0.13)));
}

/// The whole drawing, without what only the editor shows. Small pictures of samples use it too.
pub fn paint_sheet(w: &mut Window, cx: &mut App, t: &Theme, e: &Eye, s: &Sheet, with_words: bool) {
    let ink = Inks::of(t);
    for i in &s.items {
        match i {
            Item::Wire(a, b) => stroke(w, e, &[f(*a), f(*b)], ink.wire, 1.6),
            Item::Part(p) => {
                part(w, cx, t, e, p, ink.part);
                if with_words {
                    part_words(w, cx, t, e, p, &ink);
                }
            }
            Item::Flag(p, n) if with_words || n == "0" => flag(w, cx, t, e, *p, n, ink.wire),
            _ => {}
        }
    }
}

/// An eye that shows a whole drawing in a box.
pub fn whole(s: &Sheet, b: Bounds<Pixels>, edge: f32, most: f32) -> Eye {
    whole_above(s, b, edge, 0., most)
}

/// Room kept at the foot of the sheet for its floating tools, so they never lie on a part, a wire or a note.
pub const TOOLS_ROOM: f32 = 64.;

/// As [`whole`], with `below` pixels at the foot kept free. A note of an example gets one more line when the circuit
/// was changed ("Out of date: ..."), so the drawing is fitted with room for it.
pub fn whole_above(s: &Sheet, b: Bounds<Pixels>, edge: f32, below: f32, most: f32) -> Eye {
    let (l, t, r, d) = s.bounds().unwrap_or((0, 0, 640, 400));
    let d = if s.items.iter().any(|i| matches!(i, Item::Text { command: false, .. })) { d + 24 } else { d };
    let (wide, high) = ((r - l).max(64) as f32, (d - t).max(64) as f32);
    let zoom = ((f32::from(b.size.width) - 2. * edge) / wide).min((f32::from(b.size.height) - 2. * edge - below) / high).clamp(0.12, most);
    let m = point(b.center().x, b.center().y - px(below / 2.));
    Eye { zoom, origin: point(m.x - px((l as f32 + wide / 2.) * zoom), m.y - px((t as f32 + high / 2.) * zoom)) }
}

impl Volt {
    pub fn eye(&self) -> Option<Eye> {
        let a = self.area?;
        Some(Eye { zoom: self.zoom, origin: a.origin + point(px(self.pan.0), px(self.pan.1)) })
    }

    pub fn zoom_at(&mut self, p: P<Pixels>, by: f32) {
        let (Some(a), Some(e)) = (self.area, self.eye()) else { return };
        let on = e.back(p);
        self.zoom = (self.zoom * by).clamp(0.15, 6.);
        self.pan = (f32::from(p.x - a.left()) - on.0 * self.zoom, f32::from(p.y - a.top()) - on.1 * self.zoom);
    }

    fn reach(&self) -> f32 {
        7. / self.zoom
    }

    fn down(&mut self, e: &MouseDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        w.focus(&self.focus, cx);
        self.end_name(cx);
        // Another button during a drag: what moved so far is worked out, and not forgotten.
        self.end_move(cx);
        let Some(eye) = self.eye() else { return };
        let p = eye.back(e.position);
        self.pointer = p;
        if e.button == MouseButton::Right && self.tool != Tool::Pick {
            self.tool = if matches!(self.tool, Tool::Wire(Some(_))) { Tool::Wire(None) } else { Tool::Pick };
            return cx.notify();
        }
        if e.button != MouseButton::Left {
            self.drag = Some(Drag::Pan(e.position, self.pan));
            return cx.notify();
        }
        let g = if matches!(self.tool, Tool::Put(_)) { snap(p.0, p.1) } else { self.desk.magnet(p, 2.4 * self.reach()) };
        match self.tool.clone() {
            Tool::Pick => match self.desk.at(p, self.reach()) {
                Some(i) => {
                    if e.modifiers.shift {
                        if !self.desk.picked.remove(&i) {
                            self.desk.picked.insert(i);
                        }
                    } else if !self.desk.picked.contains(&i) {
                        self.desk.picked = [i].into();
                    }
                    self.picked(cx);
                    self.desk.step();
                    self.drag = Some(Drag::Move(p, (0, 0)));
                    // A press on a wire shows its curve.
                    if let Some(Item::Wire(a, _)) = self.desk.sheet.items.get(i)
                        && e.click_count == 2
                        && let Some(n) = self.nets.at(*a).filter(|n| n.name != "0").map(|n| n.name.clone())
                    {
                        self.toggle_trace(&format!("V({n})"), cx);
                    }
                }
                None => {
                    if !e.modifiers.shift {
                        self.desk.picked.clear();
                        self.picked(cx);
                    }
                    self.drag = Some(Drag::Box(p, p));
                }
            },
            Tool::Wire(None) => self.tool = Tool::Wire(Some(g)),
            Tool::Wire(Some(from)) => {
                let done = self.desk.joins(g) || e.click_count == 2;
                self.desk.wire(from, g);
                // A wire ends where it meets something; otherwise it goes on from there.
                self.tool = Tool::Wire(if done { None } else { Some(g) });
                self.picked(cx);
                self.changed(cx);
            }
            Tool::Put(name) => {
                let at = self.ghost_at(name, g);
                self.desk.place(name, at, self.turn);
                self.picked(cx);
                self.changed(cx);
                if !e.modifiers.shift {
                    self.tool = Tool::Pick;
                }
            }
            Tool::Ground => {
                self.desk.name_wire(g, "0");
                self.picked(cx);
                self.changed(cx);
            }
            Tool::Name => {
                let theme = self.theme.clone();
                let i = cx.new(|cx| Input::new("Name, such as out", theme, cx));
                w.focus(&i.read(cx).focus.clone(), cx);
                cx.subscribe_in(&i, w, |s, _, e, w, cx| match e {
                    InputEvent::Enter { .. } => {
                        s.end_name(cx);
                        w.focus(&s.focus, cx);
                    }
                    InputEvent::Escape => {
                        s.name_box = None;
                        w.focus(&s.focus, cx);
                        cx.notify();
                    }
                    _ => {}
                })
                .detach();
                // Or the sheet takes the keys back at the end of this press, and the name cannot be typed.
                w.prevent_default();
                self.name_box = Some((g, i));
                self.tool = Tool::Pick;
            }
        }
        cx.notify();
    }

    fn end_name(&mut self, cx: &mut Context<Self>) {
        let Some((at, i)) = self.name_box.take() else { return };
        let n = i.read(cx).text().trim().replace(char::is_whitespace, "_");
        if !n.is_empty() {
            self.desk.name_wire(at, &n);
            self.picked(cx);
            self.changed(cx);
        }
    }

    /// A part in hand hangs by its middle.
    fn ghost_at(&self, name: &str, p: Point) -> Point {
        let b = Placed::new(name, (0, 0), self.turn, "", "").bounds();
        let m = snap((b.0 + b.2) as f32 / 2., (b.1 + b.3) as f32 / 2.);
        (p.0 - m.0, p.1 - m.1)
    }

    fn moved(&mut self, e: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some(eye) = self.eye() else { return };
        let p = eye.back(e.position);
        self.pointer = p;
        match &mut self.drag {
            Some(Drag::Pan(from, pan)) => self.pan = (pan.0 + f32::from(e.position.x - from.x), pan.1 + f32::from(e.position.y - from.y)),
            Some(Drag::Move(from, gone)) => {
                let to = snap(p.0 - from.0, p.1 - from.1);
                if to != *gone {
                    *gone = to;
                    self.desk.drag_to(to);
                    self.nets = quarter_schematic::nets(&self.desk.sheet);
                }
            }
            Some(Drag::Box(_, to)) => *to = p,
            None => {}
        }
        cx.notify();
    }

    /// A drag of what is picked ends: what moved is straightened and worked out again.
    pub(crate) fn end_move(&mut self, cx: &mut Context<Self>) {
        let Some(Drag::Move(_, gone)) = self.drag else { return };
        self.drag = None;
        if gone == (0, 0) {
            self.desk.drop_empty_step();
        } else {
            self.desk.straighten();
            self.picked(cx);
            self.changed(cx);
        }
    }

    fn up(&mut self, _: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.end_move(cx);
        match self.drag.take() {
            Some(Drag::Box(a, b)) if (a.0 - b.0).abs() + (a.1 - b.1).abs() > 6. => {
                let more = self.desk.inside(a, b);
                self.desk.picked.extend(more);
                self.picked(cx);
            }
            _ => {}
        }
        cx.notify();
    }

    fn wheel(&mut self, e: &ScrollWheelEvent, _: &mut Window, cx: &mut Context<Self>) {
        let d = e.delta.pixel_delta(px(30.));
        // A trackpad moves the sheet; a wheel, or Ctrl with either, zooms.
        if matches!(e.delta, ScrollDelta::Pixels(_)) && !e.modifiers.control && !e.modifiers.platform {
            self.pan = (self.pan.0 + f32::from(d.x), self.pan.1 + f32::from(d.y));
        } else {
            self.zoom_at(e.position, (f32::from(d.y) / 200.).exp());
        }
        cx.notify();
    }

    pub fn sheet(&self, cx: &mut Context<Self>) -> Stateful<gpui::Div> {
        let me = cx.entity();
        div()
            .id("sheet")
            .relative()
            .size_full()
            .overflow_hidden()
            .cursor(match (&self.tool, &self.drag) {
                (_, Some(Drag::Pan(..))) => CursorStyle::ClosedHand,
                (Tool::Pick, _) => CursorStyle::Arrow,
                _ => CursorStyle::Crosshair,
            })
            .on_mouse_down(MouseButton::Left, cx.listener(Self::down))
            .on_mouse_down(MouseButton::Middle, cx.listener(Self::down))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::down))
            .on_mouse_move(cx.listener(Self::moved))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::up))
            .on_mouse_up(MouseButton::Middle, cx.listener(Self::up))
            .on_mouse_up(MouseButton::Right, cx.listener(Self::up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::up))
            .on_scroll_wheel(cx.listener(Self::wheel))
            .on_drop(cx.listener(|s, p: &gpui::ExternalPaths, _, cx| {
                if let Some(f) = p.paths().first() {
                    if f.extension().is_some_and(|e| e.eq_ignore_ascii_case("csv")) { s.add_measured(f, cx) } else { s.open(f, cx) }
                }
            }))
            .child(canvas(|_, _, _| (), move |b, (), w, cx| me.update(cx, |s, cx| s.paint(b, w, cx))).size_full())
            .children(self.name_box.as_ref().zip(self.eye()).map(|((at, i), e)| {
                let p = e.at(f(*at));
                let a = self.area.map_or_else(Default::default, |a| a.origin);
                div().absolute().left(p.x - a.x).top(p.y - a.y - px(34.)).w(px(170.)).h(px(28.)).px_2().flex().items_center().rounded_md().shadow_md().bg(c(self.theme.surface)).child(i.clone())
            }))
    }

    fn paint(&mut self, b: Bounds<Pixels>, w: &mut Window, cx: &mut App) {
        self.area = Some(b);
        if self.fit && b.size.width > px(50.) {
            let e = whole_above(&self.desk.sheet, b, 56., TOOLS_ROOM, 1.35);
            (self.zoom, self.pan) = (e.zoom, (f32::from(e.origin.x - b.left()), f32::from(e.origin.y - b.top())));
            self.fit = false;
        }
        let Some(e) = self.eye() else { return };
        let (t, ink) = (self.theme.clone(), Inks::of(&self.theme));
        if quarter_kit::prefs(cx).on("sheet.grid") {
            let step = if self.zoom < 0.55 { 64. } else { 32. } * self.zoom;
            let (mut x, mut y) = (self.pan.0.rem_euclid(step), self.pan.1.rem_euclid(step));
            let dot = c(t.line_strong).opacity(0.8);
            let first = x;
            while y < f32::from(b.size.height) {
                x = first;
                while x < f32::from(b.size.width) {
                    w.paint_quad(fill(Bounds::new(b.origin + point(px(x - 0.7), px(y - 0.7)), size(px(1.4), px(1.4))), dot));
                    x += step;
                }
                y += step;
            }
        }
        let wrong: Vec<usize> = self.answer.faults.iter().filter_map(|x| x.part).collect();
        let hot = self.over_rating();
        let picked = |i: usize| self.desk.picked.contains(&i);
        let over = if self.drag.is_none() && self.tool == Tool::Pick { self.desk.at(self.pointer, self.reach()) } else { None };
        for (i, item) in self.desk.sheet.items.iter().enumerate() {
            let pick = |or: Hsla| if picked(i) { ink.picked } else if wrong.contains(&i) { ink.wrong } else { or };
            match item {
                Item::Wire(p, q) => {
                    // A wire whose curve is shown has the colour of the curve.
                    let shown = self.nets.at(*p).and_then(|n| self.ink_of(&format!("V({})", n.name))).map(c);
                    let wide = if shown.is_some() || over == Some(i) { 2.6 } else { 1.7 };
                    stroke(w, &e, &[f(*p), f(*q)], pick(shown.unwrap_or(ink.wire)), wide);
                }
                Item::Part(p) => {
                    if picked(i) || over == Some(i) {
                        let (l, top, r, d) = p.bounds();
                        let (a, z) = (e.at((l as f32 - 6., top as f32 - 2.)), e.at((r as f32 + 6., d as f32 + 2.)));
                        w.paint_quad(fill(Bounds::from_corners(a, z), ink.picked.opacity(if picked(i) { 0.1 } else { 0.05 })).corner_radii(px(6.)));
                    }
                    if hot.contains(&i) {
                        // Over a rating in this run: a red ring round it, also while it is picked.
                        let (l, top, r, d) = p.bounds();
                        let (l, top, r, d) = (l as f32 - 8., top as f32 - 4., r as f32 + 8., d as f32 + 4.);
                        stroke(w, &e, &[(l, top), (r, top), (r, d), (l, d), (l, top)], ink.wrong, 1.8);
                    }
                    part(w, cx, &t, &e, p, pick(ink.part));
                    part_words(w, cx, &t, &e, p, &ink);
                }
                Item::Flag(p, n) => flag(w, cx, &t, &e, *p, n, pick(ink.wire)),
                Item::Text { at, text, command, .. } => {
                    let big = (12.5 * e.zoom).clamp(8., 24.);
                    for (k, l) in text.lines().enumerate() {
                        let p = e.at((at.0 as f32, at.1 as f32 - 8. + 20. * k as f32));
                        words(w, cx, &t, p, l, big, pick(if *command { ink.picked } else { ink.soft }), TextAlign::Left, None);
                    }
                    // The note of an example says what the example did. Once the circuit is changed it says it of another circuit.
                    if note_out_of_date(self.desk.is_dirty(), self.sample_note.as_deref(), text, *command) {
                        let p = e.at((at.0 as f32, at.1 as f32 - 8. + 20. * text.lines().count() as f32));
                        words(w, cx, &t, p, "Out of date: the circuit was changed after this was written.", big, pick(ink.picked), TextAlign::Left, None);
                    }
                }
                Item::Other(_) => {}
            }
        }
        for j in self.desk.joints() {
            let p = e.at(f(j));
            let r = (3.2 * e.zoom).clamp(2., 6.);
            w.paint_quad(fill(Bounds::centered_at(p, size(px(2. * r), px(2. * r))), ink.wire).corner_radii(px(r)));
        }
        // Pins that end at nothing.
        for (_, p) in self.desk.sheet.parts() {
            for q in p.pins() {
                if self.nets.at(q).is_some_and(|n| n.points.len() == 1) {
                    let m = e.at(f(q));
                    w.paint_quad(gpui::fill(Bounds::centered_at(m, size(px(7.), px(7.))), ink.wrong).corner_radii(px(3.5)));
                }
            }
        }
        self.paint_volts(&e, &t, w, cx);
        self.paint_hand(&e, &t, &ink, w, cx);
        // What is wrong, at its place.
        for x in &self.answer.faults {
            if let Some(p) = x.at {
                let m = e.at(f(p));
                w.paint_quad(gpui::fill(Bounds::centered_at(m, size(px(26.), px(26.))), ink.wrong.opacity(0.16)).corner_radii(px(13.)));
            }
        }
    }

    /// The voltage of each wire, and the current of each part, at rest.
    fn paint_volts(&self, e: &Eye, t: &Theme, w: &mut Window, cx: &mut App) {
        if self.zoom < 0.45 || !quarter_kit::prefs(cx).on("sheet.volts") || matches!(self.drag, Some(Drag::Move(..))) {
            return;
        }
        let Some(op) = self.rest() else { return };
        let (back, ink) = (c(quarter_kit::tokens::colour(t, "fill")), c(t.ink_2));
        // In an AC run the rest of the circuit is no answer: the wires say their size and phase at the cursor, or that
        // the number is the DC rest. The output carries its -3 dB point.
        let ac = self.plot().filter(|p| voltage::run_says::is_ac(p));
        let first = self.traces.iter().find(|x| x.on).map(|x| x.name.clone()).unwrap_or_else(|| "V(out)".into());
        // Read at the cursor, or where the run says most without one: never the DC rest in a run with an axis.
        let cursor = self.read_at(cx);
        let corner_of = if self.nets.all.iter().any(|n| format!("V({})", n.name).eq_ignore_ascii_case(&first)) { first } else { "V(out)".into() };
        // Where labels already stand, so that a long one (size, phase and where it was read) never lies over the next.
        let mut placed: Vec<(f32, f32, f32)> = vec![];
        for n in self.nets.all.iter().filter(|n| n.name != "0") {
            let Some(v) = op.get(&format!("V({})", n.name)).and_then(|s| s.values.first()) else { continue };
            let vname = format!("V({})", n.name);
            let value = voltage::run_says::label(self.plot(), Some(*v), &vname, "V", cursor, si);
            // On the longest level wire of this net, where there is room for a number.
            let on = self.desk.sheet.wires().filter(|(_, a, b)| a.1 == b.1 && n.points.contains(a)).max_by_key(|(_, a, b)| (a.0 - b.0).abs());
            // A supply drawn by its name alone has no room for a number, and its source shows it.
            if n.named && on.is_none() {
                continue;
            }
            let (x, y) = on.map_or((n.at.0 as f32 + 22., n.at.1 as f32), |(_, a, b)| ((a.0 + b.0) as f32 / 2., a.1 as f32));
            let p = e.at((x, y));
            // The steps and an agent speak of a wire by the name it got here.
            let by_name = !n.named && matches!(self.below, Below::Steps | Below::Ask);
            let say = if by_name { format!("{}  {value}", n.name) } else { value };
            let corner = ac.filter(|_| vname.eq_ignore_ascii_case(&corner_of)).and_then(|p| voltage::run_says::minus_3db(p, &vname)).map(|f| format!("−3 dB at {}", si(f, "Hz")));
            let wide = voltage::foot::label(&say).max(corner.as_deref().map_or(0., voltage::foot::label));
            let (x, y) = free_spot(&mut placed, f32::from(p.x), f32::from(p.y) + 5., wide, if corner.is_some() { 2 } else { 1 });
            words(w, cx, t, point(px(x), px(y)), &say, voltage::foot::LABEL.0, ink, TextAlign::Center, Some(back));
            if let Some(chip) = corner {
                let soft = c(t.action_soft);
                words(w, cx, t, point(px(x), px(y + LABEL_ROW)), &chip, voltage::foot::LABEL.0, c(t.action_soft_ink), TextAlign::Center, Some(soft));
            }
        }
    }

    /// What the tool is about to do.
    fn paint_hand(&self, e: &Eye, t: &Theme, ink: &Inks, w: &mut Window, cx: &mut App) {
        let g = if matches!(self.tool, Tool::Put(_)) { snap(self.pointer.0, self.pointer.1) } else { self.desk.magnet(self.pointer, 2.4 * self.reach()) };
        let ring = |w: &mut Window, p: Point, ink: Hsla| w.paint_quad(gpui::fill(Bounds::centered_at(e.at(f(p)), size(px(11.), px(11.))), ink.opacity(0.3)).corner_radii(px(5.5)));
        match &self.tool {
            Tool::Put(name) => {
                let p = Placed::new(name, self.ghost_at(name, g), self.turn, "", "");
                part(w, cx, t, e, &p, ink.picked.opacity(0.75));
                for q in p.pins() {
                    if self.desk.joins(q) {
                        ring(w, q, ink.picked);
                    }
                }
            }
            Tool::Wire(from) => {
                if let Some(a) = from {
                    stroke(w, e, &[f(*a), (g.0 as f32, a.1 as f32), f(g)], ink.picked, 2.);
                }
                ring(w, g, if self.desk.joins(g) { ink.picked } else { ink.soft });
            }
            Tool::Ground => flag(w, cx, t, e, g, "0", ink.picked),
            Tool::Name => ring(w, g, ink.picked),
            Tool::Pick => {}
        }
        if let Some(Drag::Box(a, b)) = self.drag {
            let (a, b) = (e.at(a), e.at(b));
            let area = Bounds::from_corners(point(a.x.min(b.x), a.y.min(b.y)), point(a.x.max(b.x), a.y.max(b.y)));
            w.paint_quad(fill(area, ink.picked.opacity(0.07)));
            w.paint_quad(gpui::fill(area, ink.picked.opacity(0.1)).corner_radii(px(6.)));
        }
    }
}

/// The picture of a part, for a button.
pub fn picture(name: &'static str, t: &Theme, high: f32) -> impl IntoElement {
    let t = t.clone();
    canvas(
        |_, _, _| (),
        move |b, (), w, cx| {
            let p = Placed::new(name, (0, 0), Turn::default(), "", "");
            let s = Sheet { items: vec![Item::Part(p.clone())], ..Sheet::default() };
            let e = whole(&s, b, 3., 0.6);
            part(w, cx, &t, &e, &p, c(t.ink_2));
        },
    )
    .w(px(34.))
    .h(px(high))
}

#[cfg(test)]
mod tests {
    use super::with_unit;

    #[test]
    fn values_are_written_as_on_paper() {
        for (v, u, want) in [("10k", "Ω", "10 kΩ"), ("1u", "F", "1 µF"), ("4.7Meg", "Ω", "4.7 MΩ"), ("5", "V", "5 V"), ("-9", "V", "-9 V"), ("SINE(0 1 1k)", "V", "SINE(0 1 1k)"), ("{r}", "Ω", "{r}"), ("2N3904", "", "2N3904")] {
            assert_eq!(with_unit(v, u), want);
        }
    }
}

#[cfg(test)]
mod fit_tests {
    use super::*;

    /// The sheet's floating tools sit at its foot: a drawing fitted to the sheet ends above them, its note and the line
    /// "Out of date" under the note included.
    #[test]
    fn the_drawing_ends_above_the_tools() {
        for id in ["low-pass", "rc", "divider", "rectifier"] {
            let s = voltage::samples::SAMPLES.iter().find(|x| x.id == id).unwrap().sheet();
            for (w, h) in [(900., 420.), (700., 300.), (1200., 600.)] {
                let b = Bounds::new(point(px(0.), px(0.)), size(px(w), px(h)));
                let e = whole_above(&s, b, 56., TOOLS_ROOM, 1.35);
                let (_, _, _, d) = s.bounds().unwrap();
                let note_end = e.at((0., d as f32 + 24.)).y;
                assert!(note_end <= px(h - TOOLS_ROOM), "{id} at {w}x{h}: the drawing ends at {note_end:?}, the tools begin at {}", h - TOOLS_ROOM);
            }
        }
    }
}

#[cfg(test)]
mod note_tests {
    use super::note_out_of_date;

    /// "The corner is at 1 / (2π R C), 1 kHz" is true of the example, and not of the example after R1 was changed.
    #[test]
    fn the_note_of_an_example_is_marked_when_the_circuit_changes() {
        let note = "The corner is at 1 / (2π R C), 1 kHz";
        assert!(!note_out_of_date(false, Some(note), note, false), "as it was drawn it is true");
        assert!(note_out_of_date(true, Some(note), note, false), "R1 changed");
        assert!(!note_out_of_date(true, Some(note), ".ac dec 50 10 100k", true), "a command is not a note");
        assert!(!note_out_of_date(true, None, note, false), "a text of the person's own is theirs");
    }
}

#[cfg(test)]
mod window_tests {
    use super::*;

    /// Escape during a drag moved the part and never worked it out: the numbers stayed those of before the move.
    #[gpui::test]
    fn a_move_ended_early_is_worked_out_again(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| quarter_kit::settings::init("Voltage", &[], cx));
        let (v, cx) = cx.add_window_view(|window, cx| Volt::new(None, window, cx));
        v.update(cx, |v, cx| v.open_sample(voltage::samples::SAMPLES.iter().find(|s| s.id == "divider").unwrap(), cx));
        cx.executor().advance_clock(std::time::Duration::from_secs(5));
        cx.run_until_parked();
        v.update(cx, |v, cx| {
            assert!(!v.answer.plots.is_empty());
            let i = v.desk.sheet.parts().find(|(_, p)| p.name() == "R1").unwrap().0;
            v.desk.picked = [i].into();
            v.desk.step();
            v.desk.move_by((16, 0));
            v.drag = Some(Drag::Move((0., 0.), (16, 0)));
            v.end_move(cx);
            assert!(v.drag.is_none() && v.answer.plots.is_empty());
        });
    }

    /// A part was dragged over the end of a wire of another part and back to where it was. The wire stayed pulled, and so did
    /// the numbers and the PASS of the drawing before it.
    #[gpui::test]
    fn a_drag_out_and_back_changes_nothing(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| quarter_kit::settings::init("Voltage", &[], cx));
        let (v, cx) = cx.add_window_view(|window, cx| Volt::new(None, window, cx));
        let mut d = voltage::desk::Desk::default();
        d.place("res", (0, 0), Turn::default());
        d.place("res", (96, 0), Turn::default());
        d.wire((112, 96), (112, 160));
        let was = d.sheet.clone();
        v.update(cx, |v, cx| v.show(d.sheet, "Two".into(), None, cx));
        cx.run_until_parked();
        v.update_in(cx, |v, w, cx| {
            let eye = v.eye().expect("the sheet is drawn");
            v.desk.picked = [v.desk.sheet.parts().next().unwrap().0].into();
            v.desk.step();
            v.drag = Some(Drag::Move((16., 48.), (0, 0)));
            for x in [112., 16.] {
                v.moved(&MouseMoveEvent { position: eye.at((x, 48.)), ..Default::default() }, w, cx);
            }
            v.end_move(cx);
            assert_eq!(v.desk.sheet, was);
        });
    }

    /// The panel at the right stayed on the resistor after a ground was put down, while Delete took the ground away.
    #[gpui::test]
    fn the_panel_is_about_what_is_picked_after_a_ground(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| quarter_kit::settings::init("Voltage", &[], cx));
        let (v, cx) = cx.add_window_view(|window, cx| Volt::new(None, window, cx));
        v.update(cx, |v, cx| v.open_sample(voltage::samples::SAMPLES.iter().find(|s| s.id == "divider").unwrap(), cx));
        cx.executor().advance_clock(std::time::Duration::from_secs(5));
        cx.run_until_parked();
        v.update(cx, |v, cx| {
            let i = v.desk.sheet.parts().find(|(_, p)| p.name() == "R1").unwrap().0;
            v.desk.picked = [i].into();
            v.picked(cx);
            v.tool = Tool::Ground;
        });
        cx.run_until_parked();
        let at = v.read_with(cx, |v, _| v.area.expect("the sheet is drawn").origin + point(px(30.), px(30.)));
        cx.simulate_click(at, gpui::Modifiers::none());
        cx.run_until_parked();
        v.read_with(cx, |v, _| {
            let flag = v.desk.picked.first().copied();
            assert!(flag.is_some_and(|i| matches!(v.desk.sheet.items[i], Item::Flag(..))), "a ground was put down");
            assert_eq!(v.boxes.about, flag);
        });
    }
}

/// The height of one row of labels on the sheet.
const LABEL_ROW: f32 = 17.;

/// Where a label `wide` across, centred on `x` at `y`, lies over no label placed before: first beside the one in its way,
/// on the same row, else a row further down. It takes `rows` rows (two with its −3 dB chip) and is then placed. Gives the
/// middle and the top of the label.
fn free_spot(placed: &mut Vec<(f32, f32, f32)>, x: f32, y: f32, wide: f32, rows: usize) -> (f32, f32) {
    let hits = |placed: &[(f32, f32, f32)], x: f32, at: f32| placed.iter().any(|&(pl, pr, py)| x - wide / 2. < pr && pl < x + wide / 2. && (0..rows).any(|k| (at + k as f32 * LABEL_ROW - py).abs() < LABEL_ROW));
    let mut spot = (x, y);
    if hits(placed, x, y) {
        // Just past the right end of what is in the way, on the same row.
        let past = placed.iter().filter(|&&(pl, pr, py)| x - wide / 2. < pr && pl < x + wide / 2. && (py - y).abs() < LABEL_ROW).map(|p| p.1).fold(f32::MIN, f32::max);
        let beside = past + LABEL_GAP + wide / 2.;
        spot = if !hits(placed, beside, y) { (beside, y) } else {
            let mut at = y;
            while hits(placed, x, at) {
                at += LABEL_ROW;
            }
            (x, at)
        };
    }
    for k in 0..rows {
        placed.push((spot.0 - wide / 2., spot.0 + wide / 2., spot.1 + k as f32 * LABEL_ROW));
    }
    spot
}

/// The room between two labels side by side.
const LABEL_GAP: f32 = 8.;

#[cfg(test)]
mod label_tests {
    /// About how wide one letter of a long label is, with the room around the label.
    const LABEL_CHAR: f32 = 6.2;

    /// Two long AC labels side by side on one wire row (the low-pass filter of the hand test of 17 December): the second
    /// moves beside the first, on its row, and nothing lies over anything.
    #[test]
    fn long_labels_never_lie_over_each_other() {
        let mut placed = vec![];
        let a = super::free_spot(&mut placed, 540., 140., 22. * LABEL_CHAR, 1);
        let b = super::free_spot(&mut placed, 640., 140., 24. * LABEL_CHAR, 2);
        assert_eq!(a, (540., 140.));
        assert_eq!(b.1, 140., "the same row");
        assert!(b.0 - 12. * LABEL_CHAR >= 540. + 11. * LABEL_CHAR, "beside it, not over it: {b:?}");
        let far = super::free_spot(&mut placed, 1100., 140., 60., 1);
        assert_eq!(far, (1100., 140.), "a label with room keeps its place");
    }
}
