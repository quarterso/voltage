//! What the window knows, and what it does.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use gpui::{Context, Entity, FocusHandle, KeyDownEvent, PathPromptOptions, Window, prelude::*};
use quarter_kit::chart::{Chart, Curve, INKS};
use quarter_kit::input::{Input, InputEvent};
use quarter_kit::report::As;
use quarter_schematic::{Item, Nets, Point, Sheet, Turn, nets, symbol};
use quarter_shell::theme::{AppId, Theme};
use quarter_spice::Plot;
use voltage::ask::Found;
use voltage::desk::Desk;
use voltage::forms::Form;
use voltage::lab::{Row, Table, beside};
use voltage::steps::{self, Block};
use voltage::stress;
use voltage::work::{Answer, work};
use voltage::{measure, scope};

use crate::limits::{Behind, Watched};

/// Why a file that is no drawing was not opened. LTspice and many loggers write their tables as .txt.
fn not_a_drawing(f: &Path, e: &str) -> String {
    let name = f.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    if voltage::bench::looks_like_capture(&name) && !name.to_lowercase().ends_with(".asc") {
        return format!("{name} is not a drawing. If it holds a table of numbers, rename it to .csv or .tsv and open it again.");
    }
    format!("Could not open {}: {e}. {OPENS}", f.display())
}

/// What to try instead, after a file that could not be opened.
const OPENS: &str = "Voltage opens LTspice drawings (.asc), SPICE netlists (.cir, .net, .sp), KiCad schematics and boards, Verilog, VHDL, and scope captures (.csv).";
/// After a capture that could not be read.
pub(crate) const CAPTURE_HELP: &str = "Save the capture on the scope as CSV, with a time column, and open that file.";

/// How long drawing may go on before the circuit is worked out again.
const PAUSE: Duration = Duration::from_millis(180);
/// Why nothing is a pass or a fail in a drawing whose file may be cut off.
pub(crate) const CUT: &str = "The file of this drawing has no line break at its end, or this netlist has no .end line, as in a file that was cut off, so parts or limits may be missing";
/// Said after a dialog for a name when what it was for is not in front any more.
pub(crate) const ANOTHER: &str = "Another drawing was opened before the name was chosen, so nothing was saved. Open the one that you want to save, and use Save as… again.";

#[derive(Clone, PartialEq)]
pub enum Tool {
    Pick,
    /// The place where the wire begins, once there is one.
    Wire(Option<Point>),
    /// The symbol to put down.
    Put(&'static str),
    Ground,
    Name,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Below {
    Curves,
    Steps,
    Ask,
    Lab,
    Netlist,
    Problems,
    Limits,
    Ratings,
}

pub enum Drag {
    /// From where on the screen, and the sheet's place then.
    Pan(gpui::Point<gpui::Pixels>, (f32, f32)),
    /// The picked things: where the pointer was on the sheet, how far they went so far.
    Move((f32, f32), Point),
    /// A box to pick in.
    Box((f32, f32), (f32, f32)),
}

/// The boxes of the panel at the right, for the part or the command they are about.
pub struct Boxes {
    pub about: Option<usize>,
    pub form: Option<Form>,
    pub all: Vec<(&'static str, Entity<Input>)>,
}

/// A question about the circuit for the person's own agent program.
pub struct Asking {
    pub question: Entity<Input>,
    /// The agents on this computer, and which of them is asked.
    pub found: Vec<Found>,
    pub which: usize,
    pub looked: bool,
    pub busy: bool,
    /// The question, what came back, the netlist it was about, and the agent that was asked.
    pub answer: Option<(String, Result<String, String>, String, &'static str)>,
    /// What the agent gets is shown in place of the answer.
    pub text: bool,
    stop: Arc<AtomicBool>,
}

pub struct Trace {
    pub name: String,
    pub on: bool,
}

pub struct Volt {
    pub focus: FocusHandle,
    pub menu: gpui::Entity<quarter_kit::menu::MenuBar>,
    pub theme: Theme,
    pub home: bool,
    /// A KiCad board or schematic is in front, to look at.
    pub bench: Option<crate::board::Bench>,
    /// A digital design is in front: Verilog, VHDL, or waves alone.
    pub chip: Option<crate::chip::Chip>,
    /// The calculators are in front.
    pub sums: Option<crate::sums::Sums>,
    /// What was written in the calculators, also while they are closed.
    pub sums_kept: crate::sums::Kept,
    pub captures: Option<crate::captures::Captures>,
    /// The folder of captures that last had limits in its file, and those limits. The next folder without any offers them.
    pub limits_before: Option<(PathBuf, String)>,
    /// What is read or written for the captures page, away from the window.
    pub capture_jobs: crate::captures::Jobs,
    /// The capture that was marked as good. It stays when a different folder is opened.
    pub beside: crate::captures::beside::State,
    /// A schematic of a board is in front, to draw.
    pub paper: Option<crate::paper::Paper>,
    pub recent: Vec<PathBuf>,
    /// The side panel of the start page.
    pub start: Start,
    pub desk: Desk,
    /// The text of a netlist, when that is in front and no drawing.
    pub deck: Entity<quarter_kit::area::Area>,
    pub file: Option<PathBuf>,
    pub title: String,
    pub nets: Nets,
    pub tool: Tool,
    pub turn: Turn,
    /// The pointer on the sheet.
    pub pointer: (f32, f32),
    pub drag: Option<Drag>,
    pub zoom: f32,
    /// The place of the sheet's origin in the panel.
    pub pan: (f32, f32),
    pub area: Option<gpui::Bounds<gpui::Pixels>>,
    /// Show the whole drawing as soon as the panel's size is known.
    pub fit: bool,
    pub answer: Answer,
    /// The drawing changed with no run after it: the answer was taken away, and the next change does not run either.
    stale: bool,
    /// The way to the answer, and before it what the picked part sees of the rest.
    pub steps: Vec<Block>,
    pub asking: Asking,
    pub working: bool,
    /// Run was pressed then: the button says Running… for a moment, and the end of the run says how it went.
    pub pressed: Option<std::time::Instant>,
    /// The answer of the last run that Run was pressed for, and what that press said beside the button.
    pub last_pressed: Option<Answer>,
    pub run_said: Option<String>,
    /// Everything reads 0 because every source only has a small AC signal: what to say, and that source.
    pub flat_note: Option<(String, usize)>,
    /// It takes long enough to say so.
    pub slow: bool,
    stop: Arc<AtomicBool>,
    pub ticket: u64,
    /// Counts the files asked for and the drawings shown: what is read beside lands only when nothing came after it. A run
    /// of the drawing has its own count, or a file that failed to open would leave the window at "Running…".
    pub opened: u64,
    /// Counts the drawings and the schematics that came in front: a dialog for a name that was open meanwhile saves nothing.
    pub shown: u64,
    /// The file of the drawing may be cut off ([`CUT`]). Until it is opened whole or saved, every check is Not checked.
    pub(crate) cut: bool,
    /// Limits or lab values were typed since the drawing was opened: Save is about them, as long as the drawing is as it was.
    pub(crate) typed_beside: bool,
    /// Counts the pages of captures. The drawing underneath keeps what is still being read for it.
    pub captures_opened: u64,
    pub chart: Entity<Chart>,
    pub traces: Vec<Trace>,
    /// Curves from a real scope, laid over the simulator's.
    pub measured: Vec<Curve>,
    /// What the note of an example says about its result: it is out of date when the circuit is changed.
    pub sample_note: Option<String>,
    /// The worked example is in front, and the Limits tab offers the capture that goes with it.
    pub example_capture: bool,
    /// The time span whose spectrum the curves show in place of the run in time. None: the run itself.
    pub spectrum: Option<(f64, f64)>,
    /// The same of the capture on the captures page.
    pub capture_spectrum: Option<(f64, f64)>,
    /// The spectrum of each curve on show: its name, the unit of the waveform, and the spectrum or why there is none.
    pub spectra: Vec<(String, &'static str, Result<voltage::spectrum::Spectrum, String>)>,
    pub below: Below,
    pub boxes: Boxes,
    pub name_box: Option<(Point, Entity<Input>)>,
    pub lab: Table,
    pub lab_boxes: Vec<[Entity<Input>; 2]>,
    /// The lab file as it was read beside the drawing: what was there is never written over unless it is still that.
    pub(crate) lab_was: Option<String>,
    /// Limits on the simulation, and a scope capture laid over it.
    pub limits: crate::limits::Limits,
    /// The same limits in the worst case of the tolerances.
    pub spread: crate::spread::Spread,
    /// What every part takes in this run, held against what it can take.
    pub ratings: crate::ratings::Ratings,
    /// Curves that a person added, and the run that is kept to compare.
    pub tune: crate::tune::Tune,
    pub notice: Option<(String, bool)>,
    pub suite: Vec<quarter_link::Installed>,
    /// The file of the drawing, to see when somebody else changes it.
    pub(crate) watch: quarter_kit::disk::Watch,
    /// The drawing, its limits file and its models as they were when they were read: the clock looks at them.
    pub(crate) behind: Behind,
    /// What is not saved, kept beside the settings until it is.
    pub drafts: quarter_kit::drafts::Keeper,
}

/// What is in front in the window, in the order in which the window draws it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Front {
    Sums,
    Captures,
    Paper,
    Start,
    /// A KiCad file that is only read.
    Board,
    /// A board layout that can be changed.
    Layout,
    Chip,
    Circuit,
}

/// Whether a menu has this command now: only what does something on the page in front. `result` is whether there is a result
/// to report.
pub fn offered(id: &str, front: Front, result: bool) -> bool {
    if matches!(id, "file.new" | "file.new-board" | "file.open" | "file.folder" | "file.new-chip" | "file.captures" | "file.versions" | "view.sums" | "view.serial" | "app.settings" | "help.about") {
        return true;
    }
    if matches!(id, "file.report" | "file.excel" | "file.copy-result") {
        return result && matches!(front, Front::Captures | Front::Chip | Front::Circuit);
    }
    match front {
        Front::Sums | Front::Start | Front::Board => false,
        Front::Captures => id == "file.save",
        Front::Layout => matches!(id, "file.save" | "file.save-as" | "edit.undo" | "edit.redo" | "edit.turn" | "edit.side" | "edit.delete" | "tool.track" | "tool.via" | "view.fit" | "view.in" | "view.out"),
        Front::Paper => id == "view.commands" || crate::paper::HERE.contains(&id),
        Front::Chip => matches!(id, "file.save" | "run" | "run.all" | "run.stop" | "view.fit" | "view.in" | "view.out" | "view.next" | "view.last" | "edit.delete"),
        Front::Circuit => id.starts_with("part.") || matches!(id, "file.save" | "file.save-as" | "run" | "run.all" | "edit.undo" | "edit.redo" | "edit.copy" | "edit.cut" | "edit.paste" | "edit.select-all" | "edit.delete" | "edit.turn" | "edit.flip" | "edit.value-up" | "edit.value-down" | "tool.wire" | "tool.ground" | "tool.name" | "view.steps" | "view.add-curve" | "view.keep-run" | "view.ask" | "view.fit" | "view.in" | "view.out"),
    }
}

/// Commands, their words and their keys.
pub const COMMANDS: &[(&str, &str, &str)] = &[
    ("file.new", "New circuit", "ctrl-n"),
    ("file.new-board", "New board schematic (KiCad)", "ctrl-alt-n"),
    ("file.open", "Open file…", "ctrl-o"),
    ("file.folder", "Open HDL project…", "ctrl-shift-o"),
    ("file.new-chip", "New HDL project…", ""),
    ("file.captures", "Check scope captures…", "ctrl-shift-k"),
    ("view.sums", "Calculators", "ctrl-k"),
    ("view.steps", "Steps to the answer", "s"),
    ("view.add-curve", "Add a curve, such as V(a,b)", "t"),
    ("view.keep-run", "Keep this run to compare", "k"),
    ("view.ask", "Ask an agent about this circuit", "ctrl-shift-a"),
    ("view.serial", "Serial monitor…", "ctrl-shift-m"),
    ("file.save", "Save", "ctrl-s"),
    ("file.save-as", "Save as…", "ctrl-shift-s"),
    ("file.report", "Save report…", "ctrl-e"),
    ("file.excel", "Export to Excel…", ""),
    ("file.copy-result", "Copy the result as text", "ctrl-shift-c"),
    ("file.versions", "Versions of this project…", "ctrl-alt-s"),
    ("run", "Run: the circuit, or the test", "f5"),
    ("run.all", "Run all tests, or the worst case", "shift-f5"),
    ("run.stop", "Stop the tests", ""),
    ("edit.undo", "Undo", "ctrl-z"),
    ("edit.redo", "Redo", "ctrl-shift-z"),
    ("edit.copy", "Copy", "ctrl-c"),
    ("edit.cut", "Cut", "ctrl-x"),
    ("edit.paste", "Paste", "ctrl-v"),
    ("edit.select-all", "Select all", "ctrl-a"),
    ("edit.delete", "Delete", "delete"),
    ("edit.turn", "Rotate", "r"),
    ("edit.flip", "Mirror horizontally", "m"),
    ("tool.wire", "Draw wire", "w"),
    ("tool.ground", "Place ground", "g"),
    ("tool.name", "Place net label", "n"),
    ("tool.power", "Place power symbol", "p"),
    ("tool.no-connect", "Place no-connect flag", "q"),
    ("tool.track", "Draw track on the board", "x"),
    ("tool.via", "Next copper layer, with a via", "l"),
    ("edit.side", "Put on the other side of the board", ""),
    ("edit.flip-down", "Mirror vertically", "shift-m"),
    ("edit.value", "Edit value", "v"),
    ("edit.value-up", "Value one step up (E24)", "alt-up"),
    ("edit.value-down", "Value one step down (E24)", "alt-down"),
    ("edit.annotate", "Number the parts (annotate)", ""),
    ("edit.annotate-all", "Number all the parts again (annotate all)", ""),
    ("part.res", "Place resistor", "shift-r"),
    ("part.cap", "Place capacitor", "shift-c"),
    ("part.ind", "Place inductor", "shift-l"),
    ("part.voltage", "Place voltage source", "shift-v"),
    ("part.diode", "Place diode", "shift-d"),
    ("view.commands", "Find command…", "ctrl-shift-p"),
    ("view.fit", "Zoom to fit", "f"),
    ("view.in", "Zoom in", "ctrl-="),
    ("view.out", "Zoom out", "ctrl--"),
    ("view.next", "To the next change of the signal", "right"),
    ("view.last", "To the change before", "left"),
    ("app.settings", "Settings", "ctrl-,"),
    ("help.about", "About Voltage", ""),
];

pub(crate) fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// What a change of the drawing does to the answer that is on show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AfterChange {
    /// A run starts, and the answer is replaced when it ends.
    Run,
    /// No run starts: the answer is of the drawing before the change, and is taken away.
    Clear,
}

/// The rule of gate blocker 2, trigger A: with "Work it out while I draw" off, a change clears the answer. Before the first
/// answer there is nothing to clear, and the first run starts.
pub fn after_change(live: bool, answered: bool) -> AfterChange {
    if live || !answered { AfterChange::Run } else { AfterChange::Clear }
}

impl Volt {
    pub fn new(file: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        quarter_kit::keep_focus(&focus, window, cx);
        let theme = quarter_kit::theme_for(window, cx);
        let menu = cx.new(|_| quarter_kit::menu::MenuBar::new(theme.clone(), vec![]));
        cx.subscribe_in(&menu, window, |s: &mut Self, _, e: &quarter_kit::menu::Pick, w, cx| s.command(&e.0, w, cx)).detach();
        let follow = |s: &mut Self, w: &mut Window, cx: &mut Context<Self>| s.use_settings(w, cx);
        cx.observe_window_appearance(window, follow).detach();
        cx.observe_global_in::<quarter_kit::Prefs>(window, follow).detach();
        cx.observe_window_activation(window, |s, w, cx| {
            if w.is_window_active() {
                quarter_kit::settings::reload(cx);
                s.find_suite(cx);
                s.look_at_design(cx);
                s.look_at_captures(cx);
                s.look_at_good(cx);
                // Saved in KiCad meanwhile: shown as it is now.
                if let Some(f) = s.paper.as_ref().filter(|p| !p.doc.is_dirty()).and_then(|p| p.path.clone().filter(|f| p.watch.changed(f))) {
                    s.open(&f, cx);
                }
                if let Some(f) = s.bench.as_ref().filter(|b| b.edit.as_ref().is_some_and(|x| !x.ed.doc().is_dirty() && x.watch.changed(&b.path))).map(|b| b.path.clone()) {
                    s.open(&f, cx);
                }
                // A drawing or its limits that were put back, or that an agent changed, are shown as they are now.
                // Not over the captures page: the drawing waits behind it (gate blocker 6, trigger D).
                s.look_behind(true, cx);
            }
        })
        .detach();
        // A change of those files is seen without a click, also while another window is in front: an editor beside this one is
        // the usual case. Ends when the window goes.
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(quarter_kit::inputs::EVERY).await;
                let looked = this.update_in(cx, |s, _, cx| {
                    s.look_behind(false, cx);
                    s.look_at_list(cx);
                });
                if looked.is_err() {
                    break;
                }
            }
        })
        .detach();
        let recent = Self::list_file().and_then(|f| std::fs::read_to_string(f).ok()).and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        let chart = cx.new(|cx| Chart::new(theme.clone(), cx));
        // A cursor on an AC curve changes what the wires say.
        cx.observe(&chart, |_, _, cx| cx.notify()).detach();
        let question = cx.new(|cx| Input::new("Your question, such as: why is the output 6.9 V?", theme.clone(), cx));
        cx.subscribe(&question, |s: &mut Self, _, e, cx| if matches!(e, InputEvent::Enter { .. }) { s.ask(cx) }).detach();
        let asking = Asking { question, found: vec![], which: 0, looked: false, busy: false, answer: None, text: false, stop: Arc::default() };
        let limits = crate::limits::Limits::new(&theme, cx);
        let spread = crate::spread::Spread::new(&theme, cx);
        let ratings = crate::ratings::Ratings::new(&theme, cx);
        let tune = crate::tune::Tune::new(&theme, window, cx);
        let deck = crate::deck::area(&theme, cx);
        let mut s = Volt {
            deck, focus, menu, theme, home: true, bench: None, chip: None, sums: None, sums_kept: Default::default(), captures: None, limits_before: None, capture_jobs: Default::default(), beside: Default::default(), paper: None, recent, start: Start::default(), desk: Desk::default(), file: None, title: "Untitled".into(), nets: Nets::default(), tool: Tool::Pick, turn: Turn::default(), pointer: (0., 0.), drag: None, zoom: 1., pan: (40., 40.),
            area: None, fit: true, answer: Answer::default(), stale: false, steps: vec![], asking, working: false, pressed: None, last_pressed: None, run_said: None, flat_note: None, slow: false, stop: Arc::default(), ticket: 0, opened: 0, shown: 0, cut: false, typed_beside: false, captures_opened: 0, chart, traces: vec![], measured: vec![], sample_note: None, example_capture: false, spectrum: None, capture_spectrum: None, spectra: vec![], below: Below::Curves, boxes: Boxes { about: None, form: None, all: vec![] }, name_box: None,
            lab: Table::default(), lab_boxes: vec![], lab_was: None, limits, spread, ratings, tune, notice: None, suite: vec![], watch: Default::default(), behind: Default::default(),
            // A test keeps nothing unless it says where.
            drafts: if cfg!(test) { Default::default() } else { quarter_kit::drafts::Keeper::new("Voltage") },
        };
        s.find_suite(cx);
        quarter_kit::drafts::follow(cx, |s| &mut s.drafts, Volt::unsaved_work);
        if let Some(r) = quarter_kit::settings::quarter_dir().and_then(|d| quarter_kit::crash::last(&d.join("Voltage"))) {
            s.notice = Some((format!("Voltage stopped by a mistake of its own last time. What happened is in {}. Nothing was sent.", r.display()), false));
        }
        match file {
            Some(f) => s.open_first(&f, cx),
            None => s.restore_left(cx),
        }
        // Unsaved work is never lost without a real question: Save, Don't save, Cancel, every time (gate blocker 4).
        let weak = cx.entity().downgrade();
        let (ask, save, gone) = (weak.clone(), weak.clone(), weak);
        quarter_kit::titlebar::before_close_ask_then(
            window,
            cx,
            move |cx| ask.update(cx, |s, cx| s.close_question(cx)).ok().flatten(),
            move |w, cx| save.update(cx, |s, cx| s.save_at_close(w, cx)).unwrap_or(false),
            move |_, cx| _ = gone.update(cx, |s, _| s.drafts.forget()),
        );
        s
    }

    /// The file of this drawing was deleted or moved by another program, and the window may hold the only copy. A blank sheet is
    /// nothing to lose.
    fn file_is_gone(&self) -> bool {
        !self.desk.sheet.items.is_empty() && self.file.as_deref().is_some_and(crate::limits::is_gone)
    }

    /// Whether the drawing would be lost if it was let go now: it was changed, or its file is gone.
    pub(crate) fn drawing_unkept(&self) -> bool {
        self.desk.is_dirty() || self.file_is_gone()
    }

    /// Save, asked while the window closes. True when nothing is left to lose. The drawing can lie behind another page, whose
    /// own Save does not write it.
    pub(crate) fn save_at_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.front() != Front::Circuit && self.file_is_gone() {
            self.save(false, cx);
            if self.drawing_unkept() {
                return false;
            }
        }
        self.command("file.save", window, cx);
        self.close_question(cx).is_none()
    }

    /// What would be lost if the window closed now, by name, or None.
    pub fn close_question(&self, cx: &gpui::App) -> Option<String> {
        let mut open = vec![];
        if self.drawing_unkept() {
            open.push(format!("the drawing \"{}\"", self.title));
        }
        if self.captures.as_ref().is_some_and(|k| k.dirty(cx)) {
            open.push("the limits".to_string());
        }
        if self.captures.as_ref().is_some_and(|k| k.boxes_typed(cx)) {
            open.push("the equipment, operator, serial or company".to_string());
        }
        // Save has no file for these three.
        if self.captures.as_ref().is_some_and(|k| k.board_typed(cx)) {
            open.push("the product, revision or condition (press Hand over to keep them)".to_string());
        }
        if self.chip.as_ref().is_some_and(|k| k.dirty()) {
            open.push("the chip design".to_string());
        }
        if self.paper.as_ref().is_some_and(|p| p.doc.is_dirty()) {
            open.push("the KiCad schematic".to_string());
        }
        if self.layout_dirty() {
            open.push("the board layout".to_string());
        }
        // A lab table of a drawing that has no file is kept nowhere (gate blocker 5), nor is one that was not written.
        if self.lab_unkept() {
            open.push("the lab table".to_string());
        }
        // Limits that no file has: typed into a drawing that was never saved, or not written beside it.
        if self.limits_unkept(cx) {
            open.push(format!("the limits of \"{}\"", self.title));
        }
        (!open.is_empty()).then(|| open.join(", "))
    }

    pub fn front(&self) -> Front {
        if self.sums.is_some() {
            Front::Sums
        } else if self.captures.is_some() {
            Front::Captures
        } else if self.paper.is_some() {
            Front::Paper
        } else if self.home {
            Front::Start
        } else if let Some(b) = &self.bench {
            if b.edit.is_some() { Front::Layout } else { Front::Board }
        } else if self.chip.is_some() {
            Front::Chip
        } else {
            Front::Circuit
        }
    }

    /// Whether the page in front has a result to report.
    pub fn has_result(&self) -> bool {
        match self.front() {
            Front::Captures => true,
            Front::Chip => self.chip.as_ref().is_some_and(|k| k.synth.is_some()),
            Front::Circuit => !self.answer.plots.is_empty(),
            _ => false,
        }
    }

    /// Something new was typed.
    pub fn touched(&mut self) {}

    /// Whether something else may take the place of what is open. Text of a design is saved first. Unsaved work is asked
    /// about before this, by [`Volt::ask_before_leaving`], with Save, Don't save, Cancel: what still stands unsaved here
    /// is refused, never dropped.
    pub fn may_leave(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.save_chip(cx) {
            return false;
        }
        if let Some(what) = self.close_question(cx) {
            self.say(format!("{what} is not saved, so nothing was opened. Save it first."), false, cx);
            return false;
        }
        // The drawing is in its file. What was kept of it, as while that file was gone, would come back over what the file holds now.
        if let Some(f) = self.file.clone().filter(|f| self.drafts.holds(f)) {
            self.drafts.done(&f);
        }
        if self.paper.take().is_some() {
            // Until something else is in front.
            self.home = true;
        }
        true
    }

    /// Asks Save, Don't save, Cancel when something unsaved would be let go, as closing the window does, and then does
    /// `again`. True when it asked: the caller stops, and `again` repeats what it was about to do.
    pub fn ask_before_leaving(&mut self, cx: &mut Context<Self>, again: impl FnOnce(&mut Self, &mut Context<Self>) + 'static) -> bool {
        if !self.save_chip(cx) {
            return true;
        }
        let Some(what) = self.close_question(cx) else { return false };
        let me = cx.entity().downgrade();
        cx.defer(move |cx| {
            if let Some(h) = cx.windows().first().copied() {
                h.update(cx, |_, w, _| quarter_kit::ask::unsaved(w, &what, move |i, _, cx| _ = me.update(cx, |s, cx| s.left_by(i, again, cx)))).ok();
            }
        });
        true
    }

    /// The answer of the question: 0 Save, 1 Don't save, anything else Cancel.
    pub(crate) fn left_by(&mut self, answer: usize, again: impl FnOnce(&mut Self, &mut Context<Self>), cx: &mut Context<Self>) {
        match answer {
            0 => {
                if self.drawing_unkept() || self.lab_unkept() || self.limits_unkept(cx) {
                    self.save(false, cx);
                }
                if self.captures.as_ref().is_some_and(|k| k.dirty(cx) || k.boxes_typed(cx) || k.board_typed(cx)) {
                    self.save_limits(cx);
                }
                if self.paper.as_ref().is_some_and(|p| p.doc.is_dirty()) {
                    self.paper_save(false, cx);
                }
                if self.layout_dirty() {
                    self.board_save(false, cx);
                }
                // A Save that asks where to is still on its way: nothing is let go until it is done, and the person tries again.
                if self.close_question(cx).is_none() {
                    again(self, cx);
                }
            }
            1 => {
                self.let_go(cx);
                again(self, cx);
            }
            _ => {}
        }
    }

    /// Don't save: what is unsaved is dropped, and never marked as saved (gate blocker 4).
    fn let_go(&mut self, cx: &mut Context<Self>) {
        self.drafts.forget();
        // The box of limits goes back to what its file holds, or to nothing.
        if self.limits_unkept(cx) {
            let was = self.limits.was.clone().unwrap_or_default();
            self.limits.text.update(cx, |a, cx| a.set(&was, cx));
            self.limits.verdicts.clear();
        }
        // So does the lab table. That of a drawing without a file goes with the drawing.
        if self.file.is_some() && self.lab_unkept() {
            self.lab = self.lab_was.as_deref().map(Table::parse).unwrap_or_default();
            self.lab_rows(cx);
        }
        if self.drawing_unkept() || (self.file.is_none() && !self.lab.rows.is_empty()) {
            self.desk = Desk::default();
            (self.file, self.cut) = (None, false);
            self.shown += 1;
            self.lab = Table::default();
            self.lab_was = None;
            self.answer.plots.clear();
            if self.captures.is_none() && self.chip.is_none() && self.paper.is_none() && self.bench.is_none() && self.sums.is_none() {
                self.home = true;
            }
        }
        if let Some(k) = &mut self.captures {
            k.let_go(cx);
        }
        if self.paper.as_ref().is_some_and(|p| p.doc.is_dirty()) {
            self.paper = None;
            self.home = true;
        }
        if self.layout_dirty() {
            self.bench = None;
            self.home = true;
        }
    }

    fn list_file() -> Option<PathBuf> {
        Some(quarter_kit::settings::quarter_dir()?.join("Voltage/recent.json"))
    }

    fn find_suite(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let found = cx
                .background_spawn(async {
                    let Some(dir) = quarter_link::cards_dir() else { return vec![] };
                    if let Ok(me) = std::env::current_exe() {
                        let _ = quarter_link::announce_answering(&dir, AppId::Voltage, env!("CARGO_PKG_VERSION"), &me, &["explain"]);
                    }
                    quarter_link::installed(&dir)
                })
                .await;
            this.update(cx, |s, cx| {
                s.suite = found;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn use_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.theme = quarter_kit::theme_for(window, cx);
        let t = self.theme.clone();
        self.chart.update(cx, |c, cx| {
            c.theme = t.clone();
            cx.notify();
        });
        if let Some(b) = &self.bench {
            b.dress(&t, cx);
        }
        if let Some(k) = &self.chip {
            k.dress(&t, cx);
        }
        if let Some(s) = &self.sums {
            s.dress(&t, cx);
        }
        self.sums_kept.dress(&t, cx);
        self.deck.update(cx, |a, _| a.theme = t.clone());
        self.beside.dress(&t, cx);
        if let Some(k) = &self.captures {
            k.dress(&t, cx);
        }
        if let Some(p) = &self.paper {
            p.dress(&t, cx);
        }
        for i in self.boxes.all.iter().map(|b| &b.1).chain(self.lab_boxes.iter().flatten()).chain(self.name_box.iter().map(|b| &b.1)).chain([&self.asking.question, &self.ratings.share, &self.tune.ask]).chain(&self.spread.usual) {
            i.update(cx, |i, _| i.theme = t.clone());
        }
        cx.notify();
    }

    pub fn say(&mut self, text: impl Into<String>, good: bool, cx: &mut Context<Self>) {
        let text = text.into();
        self.notice = Some((text.clone(), good));
        cx.notify();
        if good {
            quarter_kit::pieces::leave_after(cx, move |s: &Volt| s.notice.as_ref().is_some_and(|n| n.0 == text), |s, _| s.notice = None);
        }
    }

    // ---------- files

    pub(crate) fn show(&mut self, sheet: Sheet, title: String, file: Option<PathBuf>, cx: &mut Context<Self>) {
        self.desk = Desk::open(sheet);
        self.deck_agrees(true, cx);
        self.opened += 1;
        self.shown += 1;
        (self.cut, self.typed_beside) = (false, false);
        self.behind = Behind::default();
        (self.bench, self.chip, self.sums, self.captures, self.paper) = (None, None, None, None, None);
        (self.title, self.file, self.home, self.fit) = (title, file, false, true);
        (self.tool, self.drag, self.notice) = (Tool::Pick, None, None);
        (self.answer, self.stale) = (Answer::default(), false);
        // Of the drawing before: what stood beside its Run button.
        (self.last_pressed, self.pressed) = (None, None);
        self.sample_note = None;
        self.example_capture = false;
        (self.spectrum, self.capture_spectrum) = (None, None);
        self.spectra.clear();
        self.steps.clear();
        self.stop_asking();
        (self.asking.answer, self.asking.text) = (None, false);
        self.traces.clear();
        self.measured.clear();
        (self.below, self.spread.on, self.ratings.picked) = (Below::Curves, false, None);
        self.drop_tune(cx);
        // Read as it is, also when a spreadsheet saved it in another coding: a table that failed to read would be written over.
        self.lab_was = self.file.as_ref().and_then(|f| std::fs::read(beside(f)).ok()).map(|b| String::from_utf8_lossy(&b).into_owned());
        self.lab = self.lab_was.as_deref().map(Table::parse).unwrap_or_default();
        self.chart.update(cx, |c, cx| {
            c.cursors.clear();
            c.fit(cx);
        });
        self.lab_rows(cx);
        self.load_limits(cx);
        self.picked(cx);
        self.changed(cx);
    }

    pub fn new_drawing(&mut self, cx: &mut Context<Self>) {
        if self.ask_before_leaving(cx, |s, cx| s.new_drawing(cx)) {
            return;
        }
        if !self.may_leave(cx) {
            return;
        }
        self.show(Sheet::default(), "Untitled".into(), None, cx);
    }

    /// The example of a Monte Carlo run.
    pub fn open_tolerance_run(&mut self, cx: &mut Context<Self>) {
        if self.ask_before_leaving(cx, |s, cx| s.open_tolerance_run(cx)) {
            return;
        }
        if self.may_leave(cx) {
            self.show(voltage::samples::tolerance_run(), "Tolerance run".into(), None, cx);
        }
    }

    pub fn open_sample(&mut self, s: &voltage::samples::Sample, cx: &mut Context<Self>) {
        let id = s.id;
        if self.ask_before_leaving(cx, move |v, cx| {
            if let Some(s) = voltage::samples::SAMPLES.iter().find(|x| x.id == id) {
                v.open_sample(s, cx);
            }
        }) {
            return;
        }
        if !self.may_leave(cx) {
            return;
        }
        self.show(s.sheet(), s.title.into(), None, cx);
        self.sample_note = s.sheet().items.iter().rev().find_map(|i| if let Item::Text { text, command: false, .. } = i { Some(text.clone()) } else { None });
        self.traces = s.show.iter().map(|n| Trace { name: (*n).into(), on: true }).collect();
        self.example_capture = s.id == voltage::samples::WORKED;
    }

    /// The worked example, in one press from the start page.
    pub fn open_worked(&mut self, cx: &mut Context<Self>) {
        if let Some(s) = voltage::samples::SAMPLES.iter().find(|s| s.id == voltage::samples::WORKED) {
            self.open_sample(s, cx);
        }
    }

    pub fn open(&mut self, f: &Path, cx: &mut Context<Self>) {
        let (project, f) = (Self::project_file(f), f); let f = project.as_deref().unwrap_or(f); // a KiCad project opens at its schematic or board
        if self.took_table(f, cx) {
            return;
        }
        // A drawing that cannot be read takes nothing's place: it is refused before the one in front is asked to leave.
        let plain = !f.is_dir() && !Self::is_kicad(f) && !Self::is_design(f) && !crate::captures::is_scope_file(f) && !crate::captures::is_table(f);
        if plain && !self.only_kept(f) && let Err(e) = quarter_kit::disk::read_whole(f, quarter_kit::disk::LARGEST_SHEET).and_then(|b| Sheet::open(&crate::limits::name_of(f), &b)) {
            return self.say(not_a_drawing(f, &e), false, cx);
        }
        let again = f.to_path_buf();
        if self.ask_before_leaving(cx, move |s, cx| s.open(&again, cx)) {
            return;
        }
        if !self.may_leave(cx) {
            return;
        }
        if f.is_dir() && Self::is_captures(f) {
            return self.open_captures(f, cx);
        }
        // A scope's own file is judged with the folder that it lies in.
        if crate::captures::is_scope_file(f) {
            let folder = f.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
            return self.open_captures(folder, cx);
        }
        if Self::is_kicad(f) {
            if f.extension().is_some_and(|e| e.eq_ignore_ascii_case("kicad_sch")) && self.open_own(f, cx) {
                return;
            }
            return self.open_board(f, cx);
        }
        if Self::is_design(f) || crate::captures::is_table(f) {
            return self.open_design(f, cx);
        }
        // Taken right before the files are read, so that a change while they are read is seen as one.
        let behind = Behind::of(f);
        // One whose file is gone opens from what was kept of it.
        let kept = self.only_kept(f);
        let read = if kept {
            // `bring_back_drawing` puts the drawing in its place.
            Ok((Sheet::default(), false))
        } else {
            quarter_kit::disk::read_whole(f, quarter_kit::disk::LARGEST_SHEET).and_then(|b| Ok((Sheet::open(&crate::limits::name_of(f), &b)?, voltage::work::cut_off_in(&crate::limits::name_of(f), &b).is_some())))
        };
        match read {
            Ok((s, cut)) => {
                self.watch.set(Some(f));
                let title = f.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                self.show(s, title, Some(f.into()), cx);
                // Limits that could not be read are said, and tried again, over the stamps from before.
                let unread = self.behind.limits.said.take();
                self.behind = behind;
                if let Some(why) = &unread {
                    self.behind.limits.shut(why.clone());
                }
                if kept {
                    // Nothing passes until it is saved, as in the window from which the file went.
                    self.behind.drawing.shut(format!("{} is no longer there.", crate::limits::name_of(f)));
                }
                self.remember(f);
                if cut {
                    // The run that began in `show` does not know it yet.
                    self.cut = true;
                    self.run(PAUSE, cx);
                }
                self.bring_back_drawing(f, kept, cx);
                if let Some(why) = unread {
                    self.say_too(why, cx);
                }
                if cut {
                    self.say_too(format!("{CUT}. Nothing is checked until you open the whole file. If the drawing is whole, save it, and it is checked."), cx);
                }
            }
            Err(e) => self.say(format!("Could not open {}: {e}. {OPENS}", f.display()), false, cx),
        }
    }

    /// A table opened over a page goes where that page takes it, whichever way it came: the dialog or a drop. On the page
    /// of a folder of captures it opens its folder, and over a circuit its curves are laid. False: it opens as any other
    /// file, as on the page of one capture.
    fn took_table(&mut self, f: &Path, cx: &mut Context<Self>) -> bool {
        // The limits of a folder of captures open with their captures: what was typed and not saved comes back there.
        if f.file_name().is_some_and(|n| n == voltage::bench::LIMITS)
            && let Some(folder) = f.parent().filter(|d| Self::is_captures(d))
        {
            self.open(folder, cx);
            return true;
        }
        if f.is_dir() || !crate::captures::is_table(f) {
            return false;
        }
        if self.captures.as_ref().is_some_and(|k| !k.alone())
            && let Some(folder) = f.parent()
        {
            self.open(folder, cx);
            return true;
        }
        let circuit = self.front() == Front::Circuit;
        if circuit {
            self.add_measured(f, cx);
        }
        circuit
    }

    pub fn remember(&mut self, f: &Path) {
        self.recent.retain(|r| r != f);
        self.recent.insert(0, f.into());
        self.recent.truncate(24);
        self.keep_recent();
    }

    pub fn keep_recent(&self) {
        let Some(l) = Self::list_file() else { return };
        let _ = l.parent().map(std::fs::create_dir_all);
        let _ = serde_json::to_string_pretty(&self.recent).map(|t| std::fs::write(l, t));
    }

    pub fn ask_open(&mut self, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt: Some("Open".into()) });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(p))) = rx.await
                && let Some(f) = p.first()
            {
                this.update(cx, |s, cx| s.open(f, cx)).ok();
            }
        })
        .detach();
    }

    pub fn save(&mut self, elsewhere: bool, cx: &mut Context<Self>) {
        if let Some(f) = self.file.clone().filter(|_| !elsewhere) {
            // Only what lies beside the drawing was typed: nobody said that a drawing that may be cut off is whole.
            if self.cut && !self.desk.is_dirty() && (self.typed_beside || self.lab_unkept() || self.limits_unkept(cx)) {
                // Also what came back after a crash: a second Save does not say it either.
                self.typed_beside = true;
                return self.keep_beside(format!("The drawing {} itself was not written: its file may be cut off, and nothing of it is checked. If the drawing is whole, use Save as… with the same name.", f.display()), false, false, cx);
            }
            return self.save_to(&f, cx);
        }
        let dir = quarter_kit::save::dir(self.file.as_ref().and_then(|f| f.parent()));
        // A netlist stays one, with the ending that its file has.
        let own = self.file.as_ref().and_then(|f| f.extension()).map(|e| e.to_string_lossy().into_owned()).filter(|e| quarter_schematic::is_deck(&format!("x.{e}")));
        let ending = if self.desk.is_deck() { own.unwrap_or_else(|| "cir".into()) } else { "asc".into() };
        let name = format!("{}.{ending}", self.title.to_lowercase().replace(' ', "-"));
        let shown = self.shown;
        let rx = cx.prompt_for_new_path(&dir, Some(&name));
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(f))) = rx.await {
                let f = if ending != "asc" && quarter_schematic::is_deck(&crate::limits::name_of(&f)) { f } else { quarter_kit::save::with_extension(f, &ending) };
                quarter_kit::save::used(&f);
                this.update(cx, |s, cx| if s.shown == shown { s.save_to(&f, cx) } else { s.say(ANOTHER, false, cx) }).ok();
            }
        })
        .detach();
    }

    pub(crate) fn save_to(&mut self, f: &Path, cx: &mut Context<Self>) {
        // A file is read by its name: a netlist called .asc, or a drawing called .cir, would not open again.
        if self.desk.is_deck() != quarter_schematic::is_deck(&crate::limits::name_of(f)) {
            let (is, name) = if self.desk.is_deck() { ("a netlist", ".cir") } else { ("a drawing", ".asc") };
            return self.say(format!("Not saved: this is {is}, so give its file a name that ends in {name}."), false, cx);
        }
        // Where the file is gone, nobody's work is written over.
        if !crate::limits::is_gone(f) && !self.watch.may_write(f) {
            return self.say(quarter_kit::disk::CHANGED, false, cx);
        }
        // Who saves a netlist says that it is whole, and `.end` is how its file says so.
        if self.desk.end_deck() {
            self.deck_agrees(false, cx);
        }
        let moved = self.file.as_deref() != Some(f);
        // The model files that a drawing names are looked for beside it. In another folder they are other files, or none.
        let elsewhere = self.file.as_deref().and_then(Path::parent) != f.parent() && crate::limits::names_files(&self.desk.sheet);
        let answered = self.working || self.answer != Answer::default();
        match quarter_link::whole(f, self.desk.sheet.bytes()) {
            Ok(()) => {
                use quarter_kit::drafts::unfiled;
                for d in [f.to_path_buf(), unfiled("drawing"), unfiled("lab table"), unfiled("limits")] {
                    self.drafts.done(&d);
                }
                self.desk.mark_saved();
                self.watch.set(Some(f));
                self.file = Some(f.into());
                self.title = f.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                self.remember(f);
                // What this window wrote is no change of another program.
                let stale = self.behind.said().is_some();
                if moved {
                    // The answer stays, and with it the models that it was worked out with, unless those are other ones now.
                    let models = match (elsewhere, answered) {
                        (false, _) => std::mem::take(&mut self.behind.models),
                        (true, true) => crate::limits::Models::elsewhere(),
                        (true, false) => Default::default(),
                    };
                    self.behind = Behind { models, ..Behind::of(f) };
                } else {
                    self.behind.drawing = Watched::of(f);
                }
                // Limits typed before the drawing had this name go beside it now.
                self.keep_beside(format!("Saved {}.", f.display()), true, moved, cx);
                if stale {
                    self.drop_spread();
                    self.hold_limits(cx);
                }
                // The person looked at it and saved it: it is whole now, and its checks are made.
                let whole = std::mem::take(&mut self.cut);
                if (whole || elsewhere) && answered {
                    self.drop_spread();
                    self.run(Duration::ZERO, cx);
                    self.hold_limits(cx);
                }
            }
            Err(e) => self.say(format!("Not saved: {e}. Use Save as… to choose a different folder."), false, cx),
        }
    }

    /// Writes the lab table and the limits beside the drawing, and says `said`, with the reason when one was not written.
    /// `moved`: the drawing has another name now, so what lies beside it is not what was read here.
    fn keep_beside(&mut self, said: String, good: bool, moved: bool, cx: &mut Context<Self>) {
        let mut all = vec![said];
        all.extend([self.write_lab(moved), self.write_limits(moved, cx)].into_iter().filter_map(Result::err));
        let good = good && all.len() == 1;
        self.say(all.join(" "), good, cx);
    }

    // ---------- working it out

    /// The drawing is another one now.
    /// "Step this value": the part's value becomes a parameter with half, the same and double, and the run shows a
    /// curve for each. One undo takes it back.
    pub fn step_part(&mut self, i: usize, cx: &mut Context<Self>) {
        match self.desk.step_value(i) {
            Ok(line) => {
                self.picked(cx);
                self.changed(cx);
                self.say(format!("Added {line}. Each value gives its own curve; change the values in that line on the sheet."), true, cx);
            }
            Err(e) => self.say(e, false, cx),
        }
    }

    pub fn changed(&mut self, cx: &mut Context<Self>) {
        self.nets = nets(&self.desk.sheet);
        self.deck_agrees(false, cx);
        self.drop_spread();
        self.drop_ratings(cx);
        self.compare_kept();
        // What the last run said beside the sheet is of the drawing before.
        (self.flat_note, self.run_said) = (None, None);
        // So are the steps, also while a run is on its way.
        self.steps.clear();
        let answered = self.stale || self.answer != Answer::default();
        if after_change(quarter_kit::prefs(cx).on("run.live"), answered) == AfterChange::Run {
            self.run(PAUSE, cx);
        } else {
            // A run under way is of the drawing before this change too: it is stopped, and never lands.
            self.stop.store(true, Ordering::Relaxed);
            self.stop = Arc::default();
            self.ticket += 1;
            (self.working, self.slow) = (false, false);
            // No run starts: what was worked out is of the drawing before the change, and none of it is shown, nor
            // reported, as if it were of this one: not its faults, at parts that may be gone, nor its netlist. F5 works it
            // out again.
            (self.answer, self.stale) = (Answer::default(), true);
            self.tune.no_answer();
        }
        // The verdicts go too, also while a run is on its way: a PASS of the drawing before the change is not one of
        // this. This draws the curves.
        self.hold_limits(cx);
        cx.notify();
    }

    pub fn run(&mut self, wait: Duration, cx: &mut Context<Self>) {
        self.stop.store(true, Ordering::Relaxed);
        self.stop = Arc::default();
        self.ticket += 1;
        let (ticket, stop, rated, formulas) = (self.ticket, self.stop.clone(), self.ratings.ticket, self.tune.texts());
        let (sheet, title, dir) = (self.desk.sheet.clone(), self.title.clone(), self.file.as_ref().and_then(|f| f.parent().map(Path::to_path_buf)));
        let (cut, known) = (self.cut, self.behind.models.files());
        self.working = true;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait + Duration::from_millis(350)).await;
            this.update(cx, |s, cx| {
                if s.working && s.ticket == ticket {
                    s.slow = true;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            if stop.load(Ordering::Relaxed) {
                return;
            }
            let began = std::time::Instant::now();
            let (a, table, added, models) = cx
                .background_spawn(async move {
                    let mut a = work(&sheet, &title, dir.as_deref(), &stop);
                    if cut {
                        a.unused = Some(CUT.into());
                    }
                    let table = voltage::stress::table(&sheet, &a);
                    let added = crate::tune::all_added(&a, formulas);
                    // A model that changed since it was read is worked out again.
                    let models = crate::limits::Models::of(&a.files, known, !a.faults.is_empty());
                    (a, table, added, models)
                })
                .await;
            let ms = began.elapsed().as_millis();
            this.update(cx, |s, cx| {
                if s.ticket == ticket {
                    (s.working, s.slow) = (false, false);
                    s.flat_note = voltage::run_says::nothing_moves(&s.desk.sheet, &a);
                    if s.pressed.is_some() && s.flat_note.is_none() {
                        // Held against the last run that Run was pressed for: a run that the window made by itself after
                        // a switch of Frequency to Time is no reason to say that nothing changed.
                        let before = s.last_pressed.take().unwrap_or_default();
                        let said = voltage::run_says::done(&before, &a, ms);
                        s.last_pressed = Some(a.clone());
                        // Beside Run, where it was pressed, and not over the axis of the curves.
                        s.run_said = Some(said.clone());
                        quarter_kit::pieces::leave_after(cx, move |s: &Volt| s.run_said.as_deref() == Some(said.as_str()), |s, _| s.run_said = None);
                    }
                    (s.answer, s.stale, s.behind.models) = (a, false, models);
                    if s.ratings.ticket == rated {
                        s.ratings.table = (!s.answer.plots.is_empty() || !s.answer.faults.is_empty()).then_some(table);
                    } else {
                        // A rating was typed while the circuit was worked out.
                        s.hold_ratings(cx);
                    }
                    s.hold_limits(cx);
                    s.check_kept(cx);
                    s.added_land(added, cx);
                    // Those of the run before are not shown while these are written.
                    s.steps.clear();
                    s.work_steps(cx);
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// Writes the steps anew. What the picked part sees takes the simulator twice more, so it is done beside.
    pub fn work_steps(&mut self, cx: &mut Context<Self>) {
        // The answer of a run under way is not there yet, and the run writes them when it ends.
        if self.below != Below::Steps || self.working {
            return;
        }
        let (sheet, answer, dir, ticket) = (self.desk.sheet.clone(), self.answer.clone(), self.file.as_ref().and_then(|f| f.parent().map(Path::to_path_buf)), self.ticket);
        let part = if self.desk.picked.len() == 1 { self.desk.picked.first().copied() } else { None };
        let (stop, picked) = (self.stop.clone(), self.desk.picked.clone());
        cx.spawn(async move |this, cx| {
            let out = cx
                .background_spawn(async move {
                    // Of a circuit that was just changed there are no numbers yet.
                    let mut out = if answer.faults.is_empty() { steps::steps(&sheet, &answer) } else { vec![] };
                    if let Some(b) = part.or_else(|| steps::lone_store(&sheet)).filter(|_| !out.is_empty()).and_then(|i| steps::thevenin(&sheet, &answer, i, dir.as_deref(), &stop)) {
                        out.insert(0, b);
                    }
                    // What the picked part does comes before the rest.
                    if part.is_some() {
                        out.sort_by_key(|b| b.part != part);
                    }
                    out
                })
                .await;
            this.update(cx, |s, cx| {
                if s.ticket == ticket && s.desk.picked == picked {
                    s.steps = out;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    pub fn show_below(&mut self, b: Below, cx: &mut Context<Self>) {
        self.below = b;
        self.work_steps(cx);
        if b == Below::Ask {
            cx.spawn(async move |this, cx| {
                let found = cx.background_spawn(async { voltage::ask::find() }).await;
                this.update(cx, |s, cx| {
                    (s.asking.found, s.asking.looked) = (found, true);
                    s.asking.which = s.asking.which.min(s.asking.found.len().saturating_sub(1));
                    cx.notify();
                })
                .ok();
            })
            .detach();
        }
        cx.notify();
    }

    /// The whole text an agent would get for what stands in the box now.
    pub fn ask_text(&self, cx: &gpui::App) -> Result<String, String> {
        voltage::ask::prompt(self.asking.question.read(cx).text(), &voltage::ask::context(&self.desk.sheet, &self.title, &self.answer, &self.lab))
    }

    /// Gives the circuit and the question to the person's own agent. Only words come back.
    pub fn ask(&mut self, cx: &mut Context<Self>) {
        if self.asking.busy {
            return;
        }
        let Some(f) = self.asking.found.get(self.asking.which).cloned() else { return };
        if self.working {
            return self.say("The circuit is being worked out. Ask in a moment.", false, cx);
        }
        let text = match self.ask_text(cx) {
            Ok(t) => t,
            Err(e) => return self.say(e, false, cx),
        };
        let question = self.asking.question.read(cx).text().trim().to_string();
        let (stop, about, who) = (Arc::<AtomicBool>::default(), self.answer.netlist.clone(), f.agent.name);
        (self.asking.stop, self.asking.busy, self.asking.answer, self.asking.text) = (stop.clone(), true, None, false);
        cx.spawn(async move |this, cx| {
            let (mine, told) = (stop.clone(), cx.background_spawn(async move { voltage::ask::ask(&f, &text, &stop, voltage::ask::LIMIT) }).await);
            this.update(cx, |s, cx| {
                // Another question, or another drawing, took its place.
                if Arc::ptr_eq(&s.asking.stop, &mine) {
                    s.asking.busy = false;
                    s.asking.answer = Some((question, told, about, who));
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    pub fn stop_asking(&mut self) {
        self.asking.stop.store(true, Ordering::Relaxed);
        if std::mem::take(&mut self.asking.busy) {
            self.asking.stop = Arc::default();
        }
    }

    /// The analysis that the curves show: the last one that has an axis.
    pub fn plot(&self) -> Option<&Plot> {
        self.answer.plots.iter().rev().find(|p| p.x.len() > 1)
    }

    pub fn rest(&self) -> Option<&Plot> {
        self.answer.plots.iter().find(|p| p.title == "Operating point")
    }

    /// Where the wires and the list read the run: the cursor, else the −3 dB point of the first curve over frequency, or
    /// the end of a run in time.
    pub fn read_at(&self, cx: &gpui::App) -> Option<f64> {
        let first = self.traces.iter().find(|x| x.on).map(|x| x.name.clone()).unwrap_or_else(|| "V(out)".into());
        // A cursor on a spectrum is at a frequency, and says nothing about the run.
        let chart = self.chart.read(cx);
        chart.cursors.first().copied().filter(|_| chart.axis.as_ref() != "Frequency" || self.spectrum.is_none()).or_else(|| voltage::run_says::default_at(self.plot(), &first))
    }

    pub fn toggle_trace(&mut self, name: &str, cx: &mut Context<Self>) {
        let name = name.split(" [").next().unwrap_or(name);
        if self.tune.has(name) {
            // One that a person added is in no list to turn it on again: it goes.
            self.tune.added.retain(|a| a.text != name);
            self.traces.retain(|t| t.name != name);
            self.below = Below::Curves;
            self.draw_curves(cx);
            return cx.notify();
        }
        match self.traces.iter_mut().find(|t| t.name == name) {
            Some(t) => t.on = !t.on,
            None => self.traces.push(Trace { name: name.into(), on: true }),
        }
        self.below = Below::Curves;
        self.draw_curves(cx);
        cx.notify();
    }

    /// The curves in time, or their spectrum over the time that is in sight now.
    pub fn toggle_spectrum(&mut self, cx: &mut Context<Self>) {
        self.spectrum = match self.spectrum {
            Some(_) => None,
            None => Some(self.chart.read(cx).range()),
        };
        self.below = Below::Curves;
        self.draw_curves(cx);
        cx.notify();
    }

    pub fn ink_of(&self, name: &str) -> Option<&'static str> {
        self.traces.iter().filter(|t| t.on).position(|t| t.name == name).map(|i| INKS[i % INKS.len()])
    }

    pub fn draw_curves(&mut self, cx: &mut Context<Self>) {
        let Some(p) = self.plot() else {
            return self.chart.update(cx, |c, cx| {
                c.curves.clear();
                cx.notify();
            });
        };
        // Without a choice: what carries a name on the sheet, the output first.
        if !self.traces.iter().any(|t| t.on && (self.tune.has(&t.name) || !of_trace(p, &t.name).is_empty())) {
            // A netlist says itself what it is about: what it plots, measures and limits.
            let named: Vec<String> = if self.desk.is_deck() { voltage::deck::first_shown(&self.answer.netlist, |n| !of_trace(p, n).is_empty()) } else { self.nets.all.iter().filter(|n| n.named && n.name != "0").map(|n| format!("V({})", n.name)).filter(|n| !of_trace(p, n).is_empty()).collect() };
            // A curve of a .step run is named with its step: the trace is the name before it.
            let first = if named.is_empty() { p.series.first().map(|s| s.name.split(" [").next().unwrap_or(&s.name).to_string()).into_iter().collect() } else { named };
            self.traces = first.into_iter().take(4).map(|name| Trace { name, on: true }).collect();
        }
        let Some(p) = self.plot() else { return };
        let mut out = vec![];
        let on: Vec<&Trace> = self.traces.iter().filter(|t| t.on).collect();
        let n_on = on.len();
        let stepped = p.series.iter().any(|s| s.name.ends_with(']') && s.name.contains(" ["));
        // Each curve on the points of its own run of a .step: on points that the runs share a short pulse is gone.
        let mut curves = self.answer.curves_of(p);
        // The added curves have the points of these in a plot of their own.
        curves.extend(self.added_curves(p));
        let mut axes: Vec<(*const Plot, Rc<Vec<f64>>)> = vec![];
        for (k, (called, own, s)) in on.iter().enumerate().flat_map(|(ti, t)| curves.iter().filter(move |c| is_trace(&c.0, &t.name)).enumerate().map(move |(j, c)| (ti + j * n_on, c))) {
            let own: &Plot = own;
            let x = match axes.iter().find(|a| std::ptr::eq(a.0, own) || self.tune.has(&on[k % n_on].name) && *a.1 == own.x) {
                Some(a) => a.1.clone(),
                None => {
                    axes.push((std::ptr::from_ref(own), Rc::new(own.x.clone())));
                    axes[axes.len() - 1].1.clone()
                }
            };
            let run = if own.curve < own.x.len() { own.curve } else { 0 };
            // Each step of a trace in a colour of its own.
            let Some(ink) = (if stepped { Some(INKS[k % INKS.len()]) } else { self.ink_of(&on[k % on.len()].name) }) else { continue };
            let ink = quarter_kit::c(ink);
            let name = voltage::work::plain_name(called);
            let one = |name: String, unit, y: Vec<f64>, dashed| Curve { name: name.into(), unit, ink, x: x.clone(), y: Rc::new(y), run, dashed };
            if s.imag.is_empty() {
                out.push(one(name.into(), s.unit, s.values.clone(), false));
            } else {
                let z = || s.values.iter().zip(&s.imag);
                let phase: Vec<f64> = z().map(|(re, im)| im.atan2(*re).to_degrees()).collect();
                out.push(one(name.into(), "dB", measure::decibels(&s.values, &s.imag), false));
                out.push(one(format!("{name} phase"), "°", measure::unwrap(&phase), true));
            }
        }
        let shared: Vec<Rc<Vec<f64>>> = axes.iter().map(|a| a.1.clone()).collect();
        out.extend(self.before_curves(p, &shared, &|name| if stepped { None } else { self.ink_of(name).map(quarter_kit::c) }));
        let (axis, axis_unit, log) = (p.axis.clone(), p.axis_unit, p.log);
        let mut first_out = None;
        // A capture is in seconds: it goes over a run in time, never over an axis of volts or of hertz.
        if axis_unit == "s" {
            out.extend(self.measured.iter().cloned());
            // A capture with its band, and a cursor on its first point outside the band.
            let (more, at) = self.capture_curves(cx);
            out.extend(more);
            first_out = at;
        }
        out.extend(self.case_curves(p.title));
        self.spectra.clear();
        let (mut axis, mut axis_unit, mut log) = (axis, axis_unit, log);
        if let Some((from, to)) = self.spectrum.filter(|_| axis_unit == "s") {
            let mut lines = vec![];
            for k in out.iter().filter(|k| !crate::tune::is_before(k)) {
                // Of a .step run, the first curve: each has a time of its own.
                let n = if k.run > 0 { k.run.min(k.x.len()) } else { k.x.len() }.min(k.y.len());
                let got = voltage::spectrum::of(&k.x[..n], &k.y[..n], from, to);
                if let Ok(s) = &got {
                    lines.push(Curve { name: k.name.clone(), unit: "dB", ink: k.ink, x: Rc::new(s.hz.clone()), y: Rc::new(s.db.clone()), run: 0, dashed: k.dashed });
                }
                self.spectra.push((k.name.to_string(), k.unit, got));
            }
            (out, axis, axis_unit, log, first_out) = (lines, "Frequency".into(), "Hz", true, None);
        }
        self.chart.update(cx, |c, cx| {
            if c.axis.as_ref() != axis {
                c.cursors.clear();
                c.fit(cx);
            }
            if let Some(at) = first_out {
                c.cursors = vec![at];
            }
            (c.curves, c.axis, c.axis_unit, c.log) = (out, axis.into(), axis_unit, log);
            cx.notify();
        });
    }

    /// Lays the curves of a scope's CSV file over the simulator's.
    /// Reads a capture away from the window, so a large one does not stop it (audit M7). Every sample is kept: what is
    /// measured on the curve is the file's own.
    pub fn add_measured(&mut self, f: &Path, cx: &mut Context<Self>) {
        let (path, name) = (f.to_path_buf(), f.file_name().unwrap_or_default().to_string_lossy().into_owned());
        self.say(format!("Reading {name}…"), true, cx);
        let drawing = self.opened;
        let work = cx.background_spawn(async move { voltage::against::read_capture(&path) });
        cx.spawn(async move |this, cx| {
            let read = work.await;
            this.update(cx, |s, cx| {
                // Another drawing can be in front by now.
                if s.opened == drawing {
                    s.measured_read(read, &name, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    fn measured_read(&mut self, read: Result<scope::Capture, String>, name: &str, cx: &mut Context<Self>) {
        match read {
            Ok(c) => {
                // The reader gives seconds, volts and amperes, whatever the file is in.
                let x = Rc::new(c.time);
                let n = c.channels.len();
                let mut notes = c.notes;
                let bare: Vec<&str> = c.channels.iter().filter(|ch| ch.unit.as_deref().and_then(scope::unit).is_none()).map(|ch| ch.name.as_str()).collect();
                if !bare.is_empty() {
                    notes.push(format!("{} has no unit that is known here, and is shown as volts.", bare.join(", ")));
                }
                for (i, ch) in c.channels.into_iter().enumerate() {
                    self.measured.push(Curve { name: format!("{} measured", ch.name).into(), unit: ch.unit.as_deref().and_then(scope::unit).map_or("V", |u| u.1), ink: quarter_kit::c(INKS[(4 + i) % INKS.len()]), x: x.clone(), y: Rc::new(ch.samples), run: 0, dashed: true });
                }
                self.below = Below::Curves;
                self.draw_curves(cx);
                // They are curves over time. Over another axis, or with none in front, they are kept, and it says why none is
                // seen. A first run that is still going may bring the axis.
                let unseen = self.plot().map_or(!self.working, |p| p.axis_unit != "s");
                let good = notes.is_empty() && !unseen;
                let mut said = format!("{} from {name}.", plural(n, "measured curve", "measured curves"));
                if unseen {
                    said += " Read, but not shown: measured curves are drawn over a run in time. Click an empty place on the sheet and choose Time on the right.";
                }
                if !unseen {
                    said += " It is only drawn. To compare it with a band and have it in the report, add it in the Limits tab.";
                }
                self.say(std::iter::once(said).chain(notes).collect::<Vec<_>>().join(" "), good, cx);
            }
            Err(e) => self.say(format!("Could not read a capture from this file: {e}. {CAPTURE_HELP}"), false, cx),
        }
    }

    /// Takes the measured curves away again.
    pub fn drop_measured(&mut self, cx: &mut Context<Self>) {
        self.measured.clear();
        self.draw_curves(cx);
        cx.notify();
    }

    /// The curves as a CSV file, for a report or a spreadsheet.
    pub fn export(&mut self, cx: &mut Context<Self>) {
        // The curves on show are of the drawing before the change.
        if self.working {
            return self.say("The circuit is being worked out. Write the curves when it is done.", false, cx);
        }
        // As before a report: never the curves of a drawing or a model that is not the one on the disk.
        if self.look_behind(true, cx) {
            let why = self.behind.said().unwrap_or_else(|| "The files changed on disk and were read again.".into());
            return self.say(format!("{why} Nothing was written. Look at the curves, then try again."), false, cx);
        }
        if let Some(why) = self.behind.answer_said() {
            return self.say(format!("{why} Nothing was written."), false, cx);
        }
        // A capture that is laid over a run in time is a column of the file.
        let laid = self.limits.capture.as_ref().filter(|_| self.plot().is_some_and(|p| p.axis_unit == "s")).map(crate::limits::Captured::on_disk);
        if let Some((Some(why), _)) = &laid {
            return self.say(format!("{why} Nothing was written. Look at the curves and try again, or take the capture away."), false, cx);
        }
        let curves = self.chart.read(cx).curves.clone();
        let Some(first) = curves.first().cloned() else { return self.say("There is no curve to write yet.", false, cx) };
        let axis = self.chart.read(cx).axis.clone();
        // The runs of a .step that took points of their own keep them, each with its axis before it.
        // So does a sweep of two sources that lies over another one.
        let own = self.plot().is_some_and(|p| self.answer.runs.iter().any(|r| r.1.title == p.title)) || curves.iter().any(|c| c.run > 0 && !Rc::ptr_eq(&c.x, &first.x));
        let t = if own { own_points_csv(&axis, &curves) } else {
            let mut t = format!("{axis},{}\n", curves.iter().map(column_name).collect::<Vec<_>>().join(","));
            for (i, x) in first.x.iter().enumerate() {
                let at = |c: &Curve| if Rc::ptr_eq(&c.x, &first.x) { Some(c.y[i]) } else { quarter_kit::chart::at(c, *x) };
                t += &format!("{x:e},{}\n", curves.iter().map(|c| at(c).map(|v| format!("{v:e}")).unwrap_or_default()).collect::<Vec<_>>().join(","));
            }
            t
        };
        let mut seen = self.behind.as_seen(false);
        seen.extend(laid.map(|l| l.1));
        let dir = quarter_kit::save::dir(self.file.as_ref().and_then(|f| f.parent()));
        let rx = cx.prompt_for_new_path(&dir, Some(&format!("{}-curves.csv", self.title.to_lowercase().replace(' ', "-"))));
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(f))) = rx.await {
                let f = quarter_kit::save::with_extension(f, "csv");
                quarter_kit::save::used(&f);
                // Once more after the dialog, which can stand open for minutes.
                let out = match crate::limits::moved_since(&mut seen) {
                    Some(m) => Err(format!("{m} Look at the curves, then write them again")),
                    None => quarter_link::whole(&f, t).map_err(|e| e.to_string()),
                };
                this.update(cx, |s, cx| match out {
                    Ok(()) => s.say(format!("Wrote {}.", f.display()), true, cx),
                    Err(e) => s.say(format!("It was not written: {e}."), false, cx),
                })
                .ok();
            }
        })
        .detach();
    }

    // ---------- the panel at the right

    fn input(&self, hint: &str, text: &str, cx: &mut Context<Self>) -> Entity<Input> {
        let theme = self.theme.clone();
        cx.new(|cx| {
            let mut i = Input::new(hint, theme, cx);
            i.set(text, cx);
            i
        })
    }

    /// Makes the boxes for what is picked now.
    pub fn picked(&mut self, cx: &mut Context<Self>) {
        let one = if self.desk.picked.len() == 1 { self.desk.picked.first().copied() } else { None };
        let about = one.filter(|_| !self.desk.is_deck()).filter(|i| !matches!(self.desk.sheet.items.get(*i), Some(Item::Wire(..) | Item::Other(_)) | None));
        let mut all = vec![];
        let mut form = None;
        match about.and_then(|i| self.desk.sheet.items.get(i)).cloned() {
            Some(Item::Part(p)) => {
                all.push(("name", self.input("Name", p.name(), cx)));
                let source = symbol(&p.symbol).is_some_and(|s| matches!(s.name, "voltage" | "current"));
                let whole = format!("{} {}", p.value(), p.get("Value2")).trim().to_string();
                match Form::read(&whole).filter(|_| source) {
                    Some((f, v)) => {
                        form = Some(f);
                        self.fields(f, &v, &mut all, cx);
                    }
                    None => {
                        all.push(("value", self.input("Value", p.value(), cx)));
                        all.push(("more", self.input("More, such as W=10u L=1u", &line_text(&p, "more"), cx)));
                        if symbol(&p.symbol).is_some_and(|s| matches!(s.name, "res" | "cap" | "ind")) {
                            all.push(("tol", self.input("None of its own", &line_text(&p, "tol"), cx)));
                        }
                        for r in stress::ratings_of(&p) {
                            let text = about.map(|i| stress::rating_text(&self.desk.sheet, i, r)).unwrap_or_default();
                            all.push((r.key, self.input("None", &text, cx)));
                        }
                    }
                }
            }
            Some(Item::Flag(_, n)) => all.push(("flag", self.input("Name of this wire", &n, cx))),
            Some(Item::Text { text, .. }) => all.push(("text", self.input("Text", &text.replace('\n', "\\n"), cx))),
            _ => {
                let line = self.desk.command().map(|c| c.1.lines().next().unwrap_or_default().to_string()).unwrap_or_else(|| ".op".into());
                let (f, v) = Form::read(&line).unwrap_or((Form::Op, vec![]));
                form = Some(f);
                self.fields(f, &v, &mut all, cx);
            }
        }
        self.boxes = Boxes { about, form, all };
        self.tune.steps = (0, 0);
        self.work_steps(cx);
        for (key, b) in self.boxes.all.iter().map(|(k, b)| (*k, b.clone())).collect::<Vec<_>>() {
            cx.subscribe(&b, move |s, _, e, cx| match e {
                InputEvent::Changed => s.typed(key, cx),
                InputEvent::Enter { .. } => s.run(Duration::ZERO, cx),
                _ => {}
            })
            .detach();
        }
        cx.notify();
    }

    fn fields(&self, f: Form, v: &[String], all: &mut Vec<(&'static str, Entity<Input>)>, cx: &mut Context<Self>) {
        for (i, x) in f.fields().iter().enumerate() {
            all.push((x.label, self.input(if x.start.is_empty() { "None" } else { x.start }, v.get(i).map_or("", String::as_str), cx)));
        }
    }

    /// Gives the source that only has a small AC signal a 1 kHz sine of 1 V, and keeps its AC signal.
    pub fn make_sine(&mut self, i: usize, cx: &mut Context<Self>) {
        self.desk.step();
        if let Some(Item::Part(p)) = self.desk.sheet.items.get_mut(i) {
            let v = voltage::run_says::as_sine(p.value());
            p.set("Value", &v);
            p.set("Value2", "");
        }
        self.flat_note = None;
        self.picked(cx);
        self.changed(cx);
    }

    pub fn set_form(&mut self, f: Form, cx: &mut Context<Self>) {
        if self.boxes.form == Some(f) {
            return;
        }
        let text = f.write(&[]);
        match self.boxes.about {
            Some(i) => {
                self.desk.step();
                if let Some(Item::Part(p)) = self.desk.sheet.items.get_mut(i) {
                    p.set("Value", &text);
                    p.set("Value2", "");
                }
            }
            None => self.desk.set_command(&text),
        }
        self.picked(cx);
        self.changed(cx);
    }

    /// Something was typed in a box: it holds at once.
    fn typed(&mut self, key: &'static str, cx: &mut Context<Self>) {
        let get = |s: &Self, k: &str| s.boxes.all.iter().find(|b| b.0 == k).map(|b| b.1.read(cx).text().trim().to_string()).unwrap_or_default();
        let before = self.desk.sheet.clone();
        let values = |s: &Self, f: Form| f.fields().iter().map(|x| get(s, x.label)).collect::<Vec<_>>();
        let mut sheet = before.clone();
        // A rating is for the reader: the circuit is the same, and is not worked out again.
        let mut rating = false;
        match (self.boxes.about, self.boxes.form) {
            (Some(i), form) => match &mut sheet.items[i] {
                Item::Part(p) => match key {
                    "name" => {
                        let n = get(self, "name").replace(char::is_whitespace, "");
                        if n.is_empty() || before.parts().any(|(j, q)| j != i && q.name().eq_ignore_ascii_case(&n)) {
                            return cx.notify();
                        }
                        let was = p.name().to_string();
                        p.set("InstName", &n);
                        stress::renamed(&mut sheet, &was, &n);
                    }
                    "value" => p.set("Value", &get(self, "value")),
                    "more" => {
                        p.set("Value2", "");
                        p.set("SpiceLine", &get(self, "more"));
                    }
                    "tol" => {
                        let text = get(self, "tol");
                        // Half typed, or no percentage: the panel says so, and the drawing keeps what it had.
                        if !text.is_empty() && voltage::spread::percent(&text).is_none() {
                            return cx.notify();
                        }
                        voltage::spread::set_own(p, &text);
                    }
                    k if form.is_none() => {
                        let Some(r) = stress::ratings_of(p).iter().find(|r| r.key == k) else { return };
                        let text = get(self, k);
                        if !text.is_empty() && stress::number(&text).is_none() {
                            return cx.notify();
                        }
                        stress::set_rating(&mut sheet, i, r, &text);
                        rating = true;
                    }
                    _ => {
                        if let Some(f) = form {
                            p.set("Value", &f.write(&values(self, f)));
                            p.set("Value2", "");
                        }
                    }
                },
                Item::Flag(_, n) => {
                    let new = get(self, "flag").replace(char::is_whitespace, "_");
                    if new.is_empty() {
                        return;
                    }
                    *n = new;
                }
                Item::Text { text, .. } => *text = get(self, "text").replace("\\n", "\n"),
                _ => {}
            },
            (None, Some(f)) => {
                let line = f.write(&values(self, f));
                self.desk.set_command(&line);
                return self.changed(cx);
            }
            _ => {}
        }
        if sheet != before {
            self.desk.step();
            self.desk.sheet = sheet;
            self.lines_agree(key, cx);
            // Typed, and no arrow step: the box takes it back by itself.
            self.tune.steps = (0, 0);
            if rating { self.rated(cx) } else { self.changed(cx) }
        }
    }

    /// The boxes for the lines of a part show the same text from different sides: after one was typed in, the others follow.
    fn lines_agree(&mut self, typed: &str, cx: &mut Context<Self>) {
        let Some((i, Item::Part(p))) = self.boxes.about.and_then(|i| Some((i, self.desk.sheet.items.get(i)?))) else { return };
        for (key, b) in self.boxes.all.iter().filter(|b| b.0 != typed) {
            let text = if LINE_BOXES.contains(key) {
                line_text(p, key)
            } else if let Some((_, r)) = self.rating_of(key) {
                stress::rating_text(&self.desk.sheet, i, r)
            } else {
                continue;
            };
            if b.read(cx).text() != text {
                b.update(cx, |b, cx| b.set(&text, cx));
            }
        }
    }

    // ---------- the lab table

    pub(crate) fn lab_rows(&mut self, cx: &mut Context<Self>) {
        self.lab_boxes = self.lab.rows.clone().iter().map(|r| [self.input("By hand", &r.hand, cx), self.input("Meter", &r.measured, cx)]).collect();
        for (i, b) in self.lab_boxes.iter().enumerate() {
            for (k, b) in b.iter().enumerate() {
                cx.subscribe(b, move |s, b, e, cx| {
                    if matches!(e, InputEvent::Changed)
                        && let Some(r) = s.lab.rows.get_mut(i)
                    {
                        let t = b.read(cx).text().to_string();
                        if k == 0 { r.hand = t } else { r.measured = t }
                        s.keep_lab(cx);
                        cx.notify();
                    }
                })
                .detach();
            }
        }
    }

    /// Whether the lab table holds something that no file has.
    pub(crate) fn lab_unkept(&self) -> bool {
        let text = self.lab.write();
        // A spreadsheet can write the same table in another way.
        self.lab_was.as_ref() != Some(&text) && self.lab_was.as_deref().map(Table::parse).unwrap_or_default().write() != text
    }

    /// After each change of the table.
    fn keep_lab(&mut self, cx: &mut Context<Self>) {
        self.typed_beside = true;
        if let Err(why) = self.write_lab(false) {
            self.say(why, false, cx);
        }
    }

    /// Writes the lab table beside the drawing, or says why not.
    fn write_lab(&mut self, moved: bool) -> Result<(), String> {
        let Some(f) = self.file.as_ref().map(|f| beside(f)) else { return Ok(()) };
        let now = std::fs::read(&f).ok().map(|b| String::from_utf8_lossy(&b).into_owned());
        // Nothing was typed: the file stays as it is, also one that is read-only or that another program changed.
        if now.is_some() && !self.lab_unkept() && (!moved || now == self.lab_was) {
            return Ok(());
        }
        if moved {
            // What was read lies beside the drawing of the old name. Here this table is in no file yet.
            self.lab_was = None;
        }
        if self.lab.may_write(now.as_deref(), self.lab_was.as_deref()).map_err(|why| format!("{}: {why}", f.display()))? {
            // All of it or nothing.
            let text = self.lab.write();
            quarter_link::whole(&f, &text).map_err(|e| format!("The lab table was not saved: {e}. When {} can be written, save again.", f.display()))?;
            self.lab_was = Some(text);
        } else {
            // The file holds the same already.
            self.lab_was = now;
        }
        self.drafts.done(&f);
        Ok(())
    }

    pub fn lab_add(&mut self, what: &str, cx: &mut Context<Self>) {
        if !self.lab.rows.iter().any(|r| r.what == what) {
            self.lab.rows.push(Row { what: what.into(), ..Row::default() });
            self.lab_rows(cx);
            self.keep_lab(cx);
        }
        self.below = Below::Lab;
        cx.notify();
    }

    pub fn lab_remove(&mut self, i: usize, cx: &mut Context<Self>) {
        self.lab.rows.remove(i);
        self.lab_rows(cx);
        self.keep_lab(cx);
        cx.notify();
    }

    // ---------- commands

    pub fn key_of(&self, id: &str, cx: &gpui::App) -> String {
        let own = quarter_kit::prefs(cx).own_keys().into_iter().find(|k| k.0 == id).map(|k| k.1);
        own.unwrap_or_else(|| COMMANDS.iter().find(|c| c.0 == id).map(|c| c.2.to_string()).unwrap_or_default())
    }

    pub fn key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if quarter_kit::tab_moves(e, window, cx) {
            return;
        }
        // Typing in a box is not a command, except those with Ctrl that a box has no use for.
        let k = &e.keystroke;
        let typing = !self.focus.is_focused(window);
        let held = k.modifiers.control || k.modifiers.platform;
        // F5 and its like, and not the letter f.
        let function = k.key.len() > 1 && k.key.starts_with('f') && k.key[1..].bytes().all(|b| b.is_ascii_digit());
        if typing && (!held || matches!(k.key.as_str(), "a" | "c" | "v" | "x" | "z")) && !function {
            if k.key == "escape" {
                window.focus(&self.focus, cx);
                self.name_box = None;
                if let Some(p) = &mut self.paper {
                    p.put_away();
                }
                cx.notify();
            }
            return;
        }
        if k.key == "escape" && self.paper.is_some() {
            return self.paper_escape(cx);
        }
        if k.key == "escape" && self.front() == Front::Layout {
            return self.board_escape(cx);
        }
        if k.key == "escape" {
            self.tool = match self.tool {
                Tool::Wire(Some(_)) => Tool::Wire(None),
                _ => Tool::Pick,
            };
            // A move under way ends where it is, and is worked out as a dropped one is.
            self.end_move(cx);
            (self.notice, self.drag) = (None, None);
            if self.tool == Tool::Pick {
                self.desk.picked.clear();
                self.picked(cx);
            }
            return cx.notify();
        }
        let mut s = String::new();
        for (on, name) in [(held, "ctrl-"), (k.modifiers.alt, "alt-"), (k.modifiers.shift, "shift-")] {
            if on {
                s += name;
            }
        }
        s += if k.key == "backspace" { "delete" } else { &k.key };
        let s = if s == "ctrl-y" { "ctrl-shift-z".to_string() } else { s };
        if let Some(id) = COMMANDS.iter().map(|c| c.0).find(|id| self.key_of(id, cx) == s) {
            cx.stop_propagation();
            self.command(id, window, cx);
        }
    }

    /// Whether a key or a button of this command goes on. No key reaches past the page in front to a drawing behind it.
    fn goes_on(&self, id: &str) -> bool {
        let front = self.front();
        offered(id, front, true)
            // Save goes on to what is behind the calculators: closing the window asks about it, and its Save must work.
            || id == "file.save" && front == Front::Sums
            // These say why they do nothing here.
            || matches!(id, "run" | "file.save" | "file.save-as") && matches!(front, Front::Start | Front::Board)
    }

    pub fn command(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        // A key during a drag: what is dragged is put down first, or the drag would go on from another drawing.
        self.end_move(cx);
        if self.deck_refuses(id, cx) {
            return;
        }
        if !self.goes_on(id) {
            // This only says why there is no report here: none is ever written of a drawing that is not in front.
            if matches!(id, "file.report" | "file.excel" | "file.copy-result") {
                self.write_simulation(As::Page, cx);
            }
            return cx.notify();
        }
        match id {
            "file.new" => self.new_drawing(cx),
            "file.new-board" => self.new_paper(cx),
            "file.open" => self.ask_open(cx),
            "view.sums" => self.open_sums(cx),
            "view.serial" => quarter_serial_ui::open("voltage", "quarter.voltage", cx),
            "file.versions" => {
                let file = self.chip.as_ref().map(|k| k.root.clone()).or_else(|| self.paper.as_ref().and_then(|p| p.path.clone())).or_else(|| self.bench.as_ref().map(|b| b.path.clone())).or_else(|| self.file.clone()).or_else(|| self.recent.first().cloned());
                let unsaved = self.chip.as_ref().is_some_and(|k| k.dirty()) || self.desk.is_dirty() || self.layout_dirty() || self.paper.as_ref().is_some_and(|p| p.doc.is_dirty());
                if let Err(e) = quarter_kit::versions::show(file.as_deref(), unsaved, "quarter.voltage", cx) {
                    self.say(e, false, cx);
                }
            }
            "file.folder" => self.ask_design(false, cx),
            "file.new-chip" => self.ask_design(true, cx),
            "file.captures" => self.ask_captures(cx),
            "file.save" if self.captures.is_some() => self.save_limits(cx),
            "file.report" if self.captures.is_some() => self.write_captures(As::Page, cx),
            "file.excel" if self.captures.is_some() => self.write_captures(As::Excel, cx),
            "file.report" if self.chip.is_some() && !self.home => self.write_synth(As::Page, cx),
            "file.excel" if self.chip.is_some() && !self.home => self.write_synth(As::Excel, cx),
            "file.copy-result" if self.captures.is_some() => self.write_captures(As::Text, cx),
            "file.copy-result" if self.chip.is_some() && !self.home => self.write_synth(As::Text, cx),
            "file.copy-result" => self.write_simulation(As::Text, cx),
            "file.report" => self.write_simulation(As::Page, cx),
            "file.excel" => self.write_simulation(As::Excel, cx),
            "app.settings" => self.settings("look", cx),
            "help.about" => self.settings("about", cx),
            _ if self.paper.is_some() => self.paper_command(id, window, cx),
            _ if self.front() == Front::Layout => self.board_command(id, cx),
            // Behind the calculators, asked for by the question of the closing window.
            "file.save" if self.layout_dirty() => self.board_save(false, cx),
            _ if self.chip.is_some() && !self.home => _ = self.chip_command(id, cx),
            "run" | "file.save" | "file.save-as" if self.home => self.say("No circuit is open. Click New circuit, or open an example.", false, cx),
            "file.save" | "file.save-as" if self.bench.is_some() => self.say("This KiCad file is read-only here, so there is nothing to save. Change it in KiCad.", false, cx),
            _ if self.home || self.bench.is_some() => {}
            "file.save" => self.save(false, cx),
            "file.save-as" => self.save(true, cx),
            "run" => {
                // Every press shows: the button says Running… for a moment, and the end says how it went.
                self.pressed = Some(std::time::Instant::now());
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(Duration::from_millis(400)).await;
                    this.update(cx, |s, cx| {
                        if s.pressed.is_some_and(|p| p.elapsed() >= Duration::from_millis(350)) {
                            s.pressed = None;
                        }
                        cx.notify();
                    })
                    .ok();
                })
                .detach();
                self.run(Duration::ZERO, cx);
            }
            "run.all" => self.run_spread(cx),
            "view.add-curve" => self.ask_curve(window, cx),
            "view.keep-run" => self.keep_run(cx),
            // An arrow step keeps its part picked, so the arrows go on from there.
            "edit.undo" | "edit.redo" if self.undo_step(id == "edit.undo", cx) => {}
            "edit.value-up" | "edit.value-down" => self.step_up(id == "edit.value-up", false, cx),
            "edit.undo" | "edit.redo" => {
                if if id == "edit.undo" { self.desk.undo() } else { self.desk.redo() } {
                    self.picked(cx);
                    self.changed(cx);
                }
            }
            "edit.copy" | "edit.cut" => {
                if let Some(t) = self.desk.copy() {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(t));
                    if id == "edit.cut" {
                        self.desk.delete();
                        self.picked(cx);
                        self.changed(cx);
                    }
                }
            }
            "edit.paste" => {
                if cx.read_from_clipboard().and_then(|i| i.text()).is_some_and(|t| self.desk.paste(&t)) {
                    self.picked(cx);
                    self.changed(cx);
                }
            }
            "edit.select-all" => {
                self.desk.picked = (0..self.desk.sheet.items.len()).filter(|i| !matches!(self.desk.sheet.items[*i], Item::Other(_))).collect();
                self.picked(cx);
            }
            "edit.delete" => {
                if self.desk.delete() > 0 {
                    self.picked(cx);
                    self.changed(cx);
                }
            }
            "edit.turn" | "edit.flip" => {
                let how = if id == "edit.turn" { Turn::next } else { Turn::flip };
                if matches!(self.tool, Tool::Put(_)) {
                    self.turn = how(self.turn);
                } else if !self.desk.picked.is_empty() {
                    self.desk.turn(how);
                    self.changed(cx);
                }
            }
            "tool.wire" => self.tool = Tool::Wire(None),
            "tool.ground" => self.tool = Tool::Ground,
            "tool.name" => self.tool = Tool::Name,
            "view.steps" => self.show_below(Below::Steps, cx),
            "view.ask" => {
                self.show_below(Below::Ask, cx);
                window.focus(&self.asking.question.read(cx).focus.clone(), cx);
            }
            "view.fit" => self.fit = true,
            "view.in" | "view.out" => {
                if let Some(a) = self.area {
                    self.zoom_at(a.center(), if id == "view.in" { 1.25 } else { 0.8 });
                }
            }
            _ => {
                if let Some(s) = id.strip_prefix("part.").and_then(symbol) {
                    self.take(s.name, cx);
                }
            }
        }
        cx.notify();
    }

    /// Takes a part in hand. A press on the sheet puts it down.
    pub fn take(&mut self, name: &'static str, cx: &mut Context<Self>) {
        if self.deck_refuses("part.", cx) {
            return;
        }
        self.tool = Tool::Put(name);
        self.turn = Turn::default();
        self.desk.picked.clear();
        self.picked(cx);
    }

    pub fn settings(&mut self, page: &str, cx: &mut Context<Self>) {
        use quarter_kit::settings::{About, Command, Extra};
        let me = cx.entity();
        let about = About {
            name: "Voltage",
            app_id: "quarter.voltage",
            extras: vec![Extra {
                page: "about",
                title: "Voltage",
                about: "version about licence",
                draw: Rc::new(|t, _, _| {
                    // A long value wraps in its own column, and is never cut at the right.
                    let pair = |a: &str, b: String| gpui::div().flex().gap_4().px_4().py_2().child(gpui::div().flex_none().w(gpui::px(150.)).text_color(quarter_kit::c(t.ink_2)).child(a.to_string())).child(gpui::div().flex_1().min_w_0().whitespace_normal().child(b));
                    gpui::div()
                        .child(pair("Made by", "Quarter".into()))
                        .children(quarter_kit::settings::company(t))
                        .child(pair("Version", format!("{}, in development", env!("CARGO_PKG_VERSION"))))
                        .child(pair("Files", "LTspice drawings (.asc) and SPICE netlists (.cir, .net, .sp), as plain text".into()))
                        .child(pair("Scope files", voltage::proof::line()))
                        .child(pair("Drawn with", quarter_kit::settings::drawn_with()))
                        .into_any_element()
                }),
            }],
            commands: Rc::new(move |cx| COMMANDS.iter().map(|(id, title, _)| Command { id, title, keys: me.read(cx).key_of(id, cx) }).collect()),
            act: Rc::new(|_, _, _| {}),
        };
        let page = page.to_string();
        cx.defer(move |cx| quarter_kit::settings::open(about, &page, cx));
    }
}

#[cfg(test)]
mod open_tests {
    use std::time::Duration;

    use super::*;

    /// An example runs when it is opened: its curves or its voltages at rest are there without a press on Run, and the
    /// empty Curves panel that asks for a source, a resistor and a ground is never shown over a drawing that has them.
    #[gpui::test]
    fn an_example_runs_when_it_is_opened(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| quarter_kit::settings::init("Voltage", &[], cx));
        let (v, cx) = cx.add_window_view(|window, cx| Volt::new(None, window, cx));
        for s in voltage::samples::SAMPLES.iter() {
            v.update(cx, |v, cx| v.open_sample(s, cx));
            cx.executor().advance_clock(Duration::from_secs(5));
            cx.run_until_parked();
            let shown = v.read_with(cx, |v, _| (v.plot().is_some(), v.rest().is_some(), v.answer.faults.is_empty()));
            assert!(shown.0 || shown.1, "{}: nothing is shown after it was opened: plot {}, at rest {}, no faults {}", s.title, shown.0, shown.1, shown.2);
        }
    }

    /// With "Work it out while I draw" off, a run that was under way when the drawing changed landed after the change, and
    /// showed the PASS of the drawing before it.
    #[gpui::test]
    fn a_run_under_way_never_lands_on_a_changed_drawing(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| quarter_kit::settings::init("Voltage", &[], cx));
        let (v, cx) = cx.add_window_view(|window, cx| Volt::new(None, window, cx));
        v.update(cx, |v, cx| v.open_sample(voltage::samples::SAMPLES.iter().find(|s| s.id == "divider").unwrap(), cx));
        cx.executor().advance_clock(Duration::from_secs(5));
        cx.run_until_parked();
        let change = |v: &mut Volt, cx: &mut Context<Volt>| {
            let i = v.desk.sheet.parts().find(|(_, p)| p.name() == "R2").unwrap().0;
            if let Item::Part(p) = &mut v.desk.sheet.items[i] {
                p.set("Value", "1k");
            }
            v.changed(cx);
        };
        v.update(cx, |v, cx| {
            v.limits.text.update(cx, |a, cx| a.set("V(out) value 6.8..7 V", cx));
            v.run(Duration::ZERO, cx);
            change(v, cx);
            assert!(!v.working, "the button does not say Running of a run that was stopped");
        });
        cx.executor().advance_clock(Duration::from_secs(5));
        cx.run_until_parked();
        let shown = |v: &Volt| (v.answer.plots.len(), v.answer.netlist.len(), v.limits.verdicts.len(), v.working);
        assert_eq!(v.read_with(cx, |v, _| shown(v)), (0, 0, 0, false));
        // The next change does not run by itself either, though nothing of an answer is left.
        v.update(cx, |v, cx| change(v, cx));
        cx.executor().advance_clock(Duration::from_secs(5));
        cx.run_until_parked();
        assert_eq!(v.read_with(cx, |v, _| shown(v)), (0, 0, 0, false));
    }

    /// Measured curves laid over a Bode plot said they were there and were nowhere, and no press took them away.
    #[gpui::test]
    fn measured_curves_say_when_they_are_not_seen_and_can_be_taken_away(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("voltage-ui-measured-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("scope.csv");
        std::fs::write(&file, "Time (s),CH1 (V)\n0,0\n0.001,1\n0.002,0\n").unwrap();
        cx.update(|cx| quarter_kit::settings::init("Voltage", &[], cx));
        let (v, cx) = cx.add_window_view(|window, cx| Volt::new(None, window, cx));
        v.update(cx, |v, cx| v.open_sample(voltage::samples::SAMPLES.iter().find(|s| s.id == "low-pass").unwrap(), cx));
        cx.executor().advance_clock(Duration::from_secs(5));
        cx.run_until_parked();
        v.update(cx, |v, cx| v.add_measured(&file, cx));
        cx.run_until_parked();
        v.update(cx, |v, cx| {
            let said = v.notice.clone().unwrap_or_default();
            assert!(!said.1 && said.0.contains("in time"), "{said:?}");
            assert_eq!(v.measured.len(), 1);
            v.drop_measured(cx);
            assert!(v.measured.is_empty());
        });
        std::fs::remove_dir_all(&dir).ok();
    }

    /// A capture dropped beside the sheet, on the curves, was read as a drawing and refused.
    #[gpui::test]
    fn a_table_dropped_on_a_circuit_is_laid_over_it(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("voltage-ui-drop-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("scope.csv");
        std::fs::write(&file, "Time (s),CH1 (V)\n0,0\n0.001,1\n0.002,0\n").unwrap();
        cx.update(|cx| quarter_kit::settings::init("Voltage", &[], cx));
        let (v, cx) = cx.add_window_view(|window, cx| Volt::new(None, window, cx));
        v.update(cx, |v, cx| {
            v.open_sample(voltage::samples::SAMPLES.iter().find(|s| s.id == "rc").unwrap(), cx);
            v.open(&file, cx);
        });
        cx.run_until_parked();
        assert_eq!(v.read_with(cx, |v, _| (v.front(), v.measured.len())), (Front::Circuit, 1));
        std::fs::remove_dir_all(&dir).ok();
    }

    /// The line under an answer named the agent that stood on the button, not the one that had answered.
    #[gpui::test]
    fn an_answer_keeps_the_name_of_the_agent_that_gave_it(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| quarter_kit::settings::init("Voltage", &[], cx));
        let (v, cx) = cx.add_window_view(|window, cx| Volt::new(None, window, cx));
        v.update(cx, |v, cx| {
            v.new_drawing(cx);
        });
        cx.executor().advance_clock(Duration::from_secs(5));
        cx.run_until_parked();
        v.update(cx, |v, cx| {
            // A program that is not there: nothing is started, and the answer is that it was not.
            v.asking.found = voltage::ask::AGENTS.iter().map(|a| Found { agent: *a, path: std::env::temp_dir().join("voltage-ui-no-such-agent") }).collect();
            v.asking.question.update(cx, |q, cx| q.set("Why?", cx));
            v.ask(cx);
            v.asking.which = 1;
        });
        cx.run_until_parked();
        let who = v.read_with(cx, |v, _| v.asking.answer.as_ref().map(|a| a.3));
        assert_eq!(who, Some(voltage::ask::AGENTS[0].name));
    }

    /// The first ten minutes, as in the try-it: the worked example in one press from the start page, V1 changed as the note
    /// on the sheet says, and the report saved from its button. Driven: the clicks on both buttons and the answer to the save
    /// dialog. Not driven: the click on V1 in the drawing and the keys in its box.
    #[gpui::test]
    fn the_worked_example_is_opened_fixed_and_reported(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| quarter_kit::settings::init("Voltage", &[], cx));
        let (v, cx) = cx.add_window_view(|window, cx| Volt::new(None, window, cx));
        cx.run_until_parked();
        let click = |cx: &mut gpui::VisualTestContext, id: &'static str| {
            let place = cx.debug_bounds(id).unwrap_or_else(|| panic!("{id} is not in the window"));
            cx.simulate_click(place.center(), gpui::Modifiers::none());
            cx.executor().advance_clock(Duration::from_secs(5));
            cx.run_until_parked();
        };
        let words = |v: &Entity<Volt>, cx: &mut gpui::VisualTestContext| v.read_with(cx, |v, _| v.limits.verdicts.iter().map(|x| x.answer.word()).collect::<Vec<_>>());
        // A person with a scope file finds the way in on the first page, not behind Tools.
        assert!(cx.debug_bounds("start-captures").is_some_and(|b| b.size.width > gpui::px(0.)), "Scope captures is on the start page");
        click(cx, "worked-example");
        assert_eq!(v.read_with(cx, |v, _| v.front()), Front::Circuit);
        assert_eq!(words(&v, cx), ["PASS", "FAIL"]);
        v.update(cx, |v, cx| {
            let i = v.desk.sheet.parts().find(|(_, p)| p.name() == "V1").unwrap().0;
            v.desk.picked = [i].into();
            v.picked(cx);
            let high = v.boxes.all.iter().find(|b| b.0 == "High for").expect("V1 is a pulse").1.clone();
            high.update(cx, |b, cx| b.set("7m", cx));
            v.typed("High for", cx);
            // This test has no settings, so "Work it out while I draw" is off.
            v.run(Duration::ZERO, cx);
        });
        cx.executor().advance_clock(Duration::from_secs(5));
        cx.run_until_parked();
        assert_eq!(words(&v, cx), ["PASS", "PASS"]);
        let dir = std::env::temp_dir().join(format!("voltage-ui-worked-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let to = dir.join("report.html");
        click(cx, "save-report");
        assert!(cx.did_prompt_for_new_path(), "Save report asks for a name: {:?}", v.read_with(cx, |v, _| v.notice.clone()));
        let name = to.clone();
        cx.simulate_new_path_selection(move |_| Some(name));
        cx.run_until_parked();
        let page = std::fs::read_to_string(&to).expect("the report was written");
        assert!(page.contains("All 2 checks passed") && page.contains("vtop"), "{}", &page[..page.len().min(2000)]);
        std::fs::remove_dir_all(&dir).ok();
    }

    /// The whole first job with no file of one's own: the worked example, fixed, its example capture, and the page to hand in.
    #[gpui::test]
    fn the_worked_example_and_its_capture_end_in_a_page(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| quarter_kit::settings::init("Voltage", &[], cx));
        let (v, cx) = cx.add_window_view(|window, cx| Volt::new(None, window, cx));
        v.update(cx, |v, cx| v.open_worked(cx));
        cx.executor().advance_clock(Duration::from_secs(5));
        cx.run_until_parked();
        let click = |cx: &mut gpui::VisualTestContext, id: &'static str| {
            let place = cx.debug_bounds(id).unwrap_or_else(|| panic!("{id} is not in the window"));
            cx.simulate_click(place.center(), gpui::Modifiers::none());
            cx.executor().advance_clock(Duration::from_secs(5));
            cx.run_until_parked();
        };
        click(cx, "tab Limits");
        click(cx, "example-capture");
        // Before the fix the board does not do what the drawing says.
        assert_eq!(v.read_with(cx, |v, _| v.limits.capture.as_ref().map(|k| k.verdict().word())), Some("FAIL"));
        v.update(cx, |v, cx| {
            let i = v.desk.sheet.parts().find(|(_, p)| p.name() == "V1").unwrap().0;
            v.desk.picked = [i].into();
            v.picked(cx);
            let high = v.boxes.all.iter().find(|b| b.0 == "High for").expect("V1 is a pulse").1.clone();
            high.update(cx, |b, cx| b.set("7m", cx));
            v.typed("High for", cx);
            v.run(Duration::ZERO, cx);
        });
        cx.executor().advance_clock(Duration::from_secs(5));
        cx.run_until_parked();
        v.read_with(cx, |v, _| {
            let k = v.limits.capture.as_ref().expect("the capture stays over a change");
            assert_eq!(k.verdict().word(), "PASS", "{}", k.said);
        });
        let dir = std::env::temp_dir().join(format!("voltage-ui-page-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let to = dir.join("report.html");
        click(cx, "save-report");
        let name = to.clone();
        cx.simulate_new_path_selection(move |_| Some(name));
        cx.run_until_parked();
        let page = std::fs::read_to_string(&to).expect("the report was written");
        for word in ["All 3 checks passed", "Scope capture against the simulation", "example-capture.csv", "No scope measured it"] {
            assert!(page.contains(word), "{word}");
        }
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Limits typed into an example went out of sight without a question when a person went back to the start page.
    #[gpui::test]
    fn going_back_to_the_start_asks_about_limits_that_are_not_saved(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| quarter_kit::settings::init("Voltage", &[], cx));
        let (v, cx) = cx.add_window_view(|window, cx| Volt::new(None, window, cx));
        v.update_in(cx, |v, w, cx| {
            v.open_worked(cx);
            v.limits.text.update(cx, |a, cx| a.set("V(out) max <= 3.6 V", cx));
            v.to_start(StartPage::Start, w, cx);
            assert!(!v.home && quarter_kit::ask::is_open(w), "it asks first");
        });
        // Don't save is the button in the middle.
        cx.update(|w, cx| quarter_kit::ask::answer(1, w, cx));
        cx.run_until_parked();
        assert!(v.read_with(cx, |v, _| v.home));
    }

    /// Job 52 in the window: open the divider, pick R1, click "Step this value". By hand, V(out) = 10 V × 2.2 / (R1 + 2.2) with
    /// R1 of 0.5, 1 and 2 kΩ is 8.148, 6.875 and 5.238 V. Driven: the click on the button, by its place in the layout, and the
    /// run after it. Not driven: the click on the part in the drawing (it is picked in the desk) and the key F5.
    #[gpui::test]
    fn a_click_on_step_this_value_runs_the_drawing_at_half_the_same_and_twice(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| quarter_kit::settings::init("Voltage", &[], cx));
        let (v, cx) = cx.add_window_view(|window, cx| Volt::new(None, window, cx));
        v.update(cx, |v, cx| v.open_sample(voltage::samples::SAMPLES.iter().find(|s| s.id == "divider").unwrap(), cx));
        cx.executor().advance_clock(Duration::from_secs(5));
        cx.run_until_parked();
        v.update(cx, |v, cx| {
            let i = v.desk.sheet.parts().find(|(_, p)| p.name() == "R1").unwrap().0;
            v.desk.picked = [i].into();
            v.picked(cx);
            cx.notify();
        });
        cx.run_until_parked();
        let place = cx.debug_bounds("step-value").expect("the button is in the side panel");
        cx.simulate_click(place.center(), gpui::Modifiers::none());
        cx.executor().advance_clock(Duration::from_secs(5));
        cx.run_until_parked();
        // This test has no settings, so "Work it out while I draw" is off: the old curves are gone, and F5 runs it.
        assert!(v.read_with(cx, |v, _| v.answer.plots.is_empty()), "the click changed the drawing");
        v.update(cx, |v, cx| v.run(Duration::ZERO, cx));
        cx.executor().advance_clock(Duration::from_secs(5));
        cx.run_until_parked();
        let (faults, x, y, title) = v.read_with(cx, |v, _| {
            let p = v.answer.plots.iter().find(|p| p.title == "Steps at rest").expect("the steps were run");
            (v.answer.faults.clone(), p.x.clone(), p.get("V(out)").unwrap().values.clone(), v.plot().map(|p| p.title))
        });
        assert!(faults.is_empty(), "{faults:?}");
        assert_eq!((x, title), (vec![500., 1000., 2000.], Some("Steps at rest")));
        for (got, want) in y.iter().zip([8.148, 6.875, 5.238]) {
            assert!((got - want).abs() < 1e-3, "{got} is not {want}");
        }
    }

    /// Limits typed before a drawing has a file are kept beside it when it is saved, also under another name, and until
    /// then leaving the drawing asks.
    #[gpui::test]
    fn limits_typed_before_the_first_save_are_written_with_the_drawing(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| quarter_kit::settings::init("Voltage", &[], cx));
        let (v, cx) = cx.add_window_view(|window, cx| Volt::new(None, window, cx));
        let dir = std::env::temp_dir().join(format!("voltage-ui-limits-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let typed = "V(out) max <= 3.6 V";
        v.update(cx, |v, cx| {
            v.new_drawing(cx);
            assert_eq!(v.close_question(cx), None, "nothing typed, nothing to ask");
            v.limits.text.update(cx, |a, cx| a.set(typed, cx));
            assert_eq!(v.close_question(cx), Some("the limits of \"Untitled\"".into()));
            v.save_to(&dir.join("amp.asc"), cx);
        });
        assert_eq!(std::fs::read_to_string(dir.join("amp.limits.txt")).ok().as_deref(), Some(typed));
        v.update(cx, |v, cx| {
            assert_eq!(v.close_question(cx), None, "they are kept now");
            v.save_to(&dir.join("amp-2.asc"), cx);
        });
        assert_eq!(std::fs::read_to_string(dir.join("amp-2.limits.txt")).ok().as_deref(), Some(typed));
        // Don't save lets them go, and asks no more.
        v.update(cx, |v, cx| {
            v.new_drawing(cx);
            v.limits.text.update(cx, |a, cx| a.set(typed, cx));
            v.left_by(1, |_, _| {}, cx);
            assert_eq!(v.close_question(cx), None);
            assert_eq!(v.limits.text.read(cx).text(), "");
        });
        std::fs::remove_dir_all(&dir).ok();
    }

    /// With "Work it out while I draw" off, a change takes the verdicts and the measured numbers away with the curves.
    /// By hand: 10 V over 1 k and 2.2 k is 6.875 V, and over 1 k and 1 k it is 5 V.
    #[gpui::test]
    fn a_change_that_is_not_worked_out_leaves_no_pass(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| quarter_kit::settings::init("Voltage", &[], cx));
        let (v, cx) = cx.add_window_view(|window, cx| Volt::new(None, window, cx));
        v.update(cx, |v, cx| {
            v.open_sample(voltage::samples::SAMPLES.iter().find(|s| s.id == "divider").unwrap(), cx);
            v.desk.sheet.items.push(Item::Text { at: (0, 640), text: ".meas op vo FIND V(out) AT=0".into(), command: true, look: "Left 2".into() });
            v.limits.text.update(cx, |a, cx| a.set("V(out) value 6.8..7 V\nvo value 6.8..7 V", cx));
            v.run(Duration::ZERO, cx);
        });
        cx.executor().advance_clock(Duration::from_secs(5));
        cx.run_until_parked();
        v.update(cx, |v, cx| {
            v.hold_limits(cx);
            let held = v.limits.verdicts.iter().filter(|x| x.answer == quarter_report::limits::Answer::Held).count();
            assert_eq!((held, v.answer.meas.len()), (2, 1), "{:?}", v.limits.verdicts);
            let i = v.desk.sheet.parts().find(|(_, p)| p.name() == "R2").unwrap().0;
            if let Item::Part(p) = &mut v.desk.sheet.items[i] {
                p.set("Value", "1k");
            }
            v.changed(cx);
            assert_eq!((v.limits.verdicts.len(), v.answer.meas.len()), (0, 0), "{:?}", v.limits.verdicts);
            // A limit typed now is not held against the run before the change.
            v.limits.text.update(cx, |a, cx| a.set("vo value 6.8..7 V", cx));
            v.hold_limits(cx);
            assert!(v.limits.verdicts.is_empty(), "{:?}", v.limits.verdicts);
        });
    }
}

#[cfg(test)]
mod report_tests {
    use super::{COMMANDS, Front, offered};

    #[test]
    fn a_report_is_offered_for_captures_or_a_worked_out_drawing_only() {
        assert!(offered("file.report", Front::Captures, true) && offered("file.excel", Front::Circuit, true));
        assert!(!offered("file.report", Front::Circuit, false), "nothing worked out");
        assert!(!offered("file.excel", Front::Start, true), "the start page");
        assert!(!offered("file.report", Front::Board, true), "a KiCad file in front is not the drawing behind it");
    }

    /// The menus of the start page had Run, Undo and Place resistor, and none of them did anything there.
    #[test]
    fn a_menu_has_only_what_does_something_on_the_page_in_front() {
        for id in ["run", "edit.undo", "part.res", "file.save", "view.fit"] {
            assert!(!offered(id, Front::Start, false), "{id} on the start page");
            assert!(offered(id, Front::Circuit, false), "{id} on a circuit");
        }
        assert!(!offered("tool.power", Front::Circuit, true) && offered("tool.power", Front::Paper, true));
        // Every command is in the menu of some page.
        let all = [Front::Sums, Front::Captures, Front::Paper, Front::Start, Front::Board, Front::Layout, Front::Chip, Front::Circuit];
        for (id, _, _) in COMMANDS {
            assert!(all.iter().any(|f| offered(id, *f, true)), "{id} is in no menu");
        }
    }
}

/// The boxes of a part that hold a piece of its lines: its value, all that stands behind it, and its tolerance.
const LINE_BOXES: [&str; 3] = ["value", "more", "tol"];

/// What such a box shows of a part.
fn line_text(p: &quarter_schematic::Placed, key: &str) -> String {
    match key {
        "value" => p.value().to_string(),
        "more" => format!("{} {}", p.get("Value2"), p.get("SpiceLine")).trim().to_string(),
        "tol" => match voltage::spread::own(p) {
            None => String::new(),
            Some(Ok(t)) => voltage::spread::percent_text(t).trim_end_matches(" %").to_string(),
            Some(Err(text)) => text,
        },
        _ => String::new(),
    }
}

/// What the start page keeps: which page of the rail is in front, and the days folded away.
pub struct Start {
    /// Which page of the rail is in front.
    pub page: StartPage,
    pub folded: Vec<String>,
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum StartPage {
    #[default]
    Start,
    Examples,
    Tools,
}

impl Default for Start {
    fn default() -> Self {
        Start { page: StartPage::Start, folded: vec![] }
    }
}

/// The name of a curve over its column of a CSV file. One with a comma, such as V(in,out), stands between quotes.
fn column_name(c: &Curve) -> String {
    let name = if c.unit.is_empty() { c.name.to_string() } else { format!("{} ({})", c.name, c.unit) };
    if name.contains([',', '"']) { format!("\"{}\"", name.replace('"', "\"\"")) } else { name }
}

/// Curves that do not share their points, as a table: the axis and the values of each beside one another, as many rows as the
/// longest has.
fn own_points_csv(axis: &str, curves: &[Curve]) -> String {
    let mut t = curves.iter().map(|c| format!("{axis},{}", column_name(c))).collect::<Vec<_>>().join(",") + "\n";
    for i in 0..curves.iter().map(|c| c.x.len()).max().unwrap_or(0) {
        t += &(curves.iter().map(|c| c.x.get(i).zip(c.y.get(i)).map_or(",".into(), |(x, y)| format!("{x:e},{y:e}"))).collect::<Vec<String>>().join(",") + "\n");
    }
    t
}

/// The curves of a trace: the one of that name, or with `.step` one for each step, named "V(out) [C=10n]".
fn of_trace<'a>(p: &'a Plot, name: &str) -> Vec<&'a quarter_spice::Series> {
    p.series.iter().filter(|s| is_trace(&s.name, name)).collect()
}

/// Whether a curve is of this trace: "V(out)", or "V(out) [C=10n]" of one step.
pub(crate) fn is_trace(curve: &str, name: &str) -> bool {
    curve.eq_ignore_ascii_case(name) || curve.get(..name.len()).is_some_and(|h| h.eq_ignore_ascii_case(name)) && curve.get(name.len()..).is_some_and(|r| r.starts_with(" [") && r.ends_with(']'))
}

#[cfg(test)]
mod rule_tests {
    use super::*;

    /// Two runs with points of their own: 5 V at 2 s is only in the first, and stays in the file.
    #[test]
    fn curves_with_points_of_their_own_are_written_beside_one_another() {
        let one = |name: &'static str, x: Vec<f64>, y: Vec<f64>| Curve { name: name.into(), unit: "V", ink: quarter_kit::c(INKS[0]), x: Rc::new(x), y: Rc::new(y), run: 0, dashed: false };
        let t = own_points_csv("Time", &[one("a", vec![0., 2., 4.], vec![0., 5., 0.]), one("b", vec![0., 4.], vec![1., 1.])]);
        assert_eq!(t, "Time,a (V),Time,b (V)\n0e0,0e0,0e0,1e0\n2e0,5e0,4e0,1e0\n4e0,0e0,,\n");
        let t = own_points_csv("Time", &[one("V(in,out)", vec![0.], vec![1.])]);
        assert_eq!(t, "Time,\"V(in,out) (V)\"\n0e0,1e0\n", "a name with a comma is one column");
    }

    /// Gate blocker 2, trigger A, as a rule with no window: with "Work it out while I draw" off, a change clears the answer on
    /// show; with it on, a run starts. Before any answer the first run starts, whatever the setting.
    #[test]
    fn with_live_off_a_change_clears_the_answer() {
        assert_eq!(after_change(false, true), AfterChange::Clear);
        assert_eq!(after_change(true, true), AfterChange::Run);
        assert_eq!(after_change(false, false), AfterChange::Run);
        assert_eq!(after_change(true, false), AfterChange::Run);
    }

    /// A table that LTspice wrote as .txt was refused with "it does not begin with Version".
    #[test]
    fn a_table_in_a_txt_file_says_what_to_do() {
        let said = |name: &str| not_a_drawing(Path::new(name), "it does not begin with Version");
        assert_eq!(said("Draft1.txt"), "Draft1.txt is not a drawing. If it holds a table of numbers, rename it to .csv or .tsv and open it again.");
        for name in ["rc.asc", "notes.txt", "photo.pdf"] {
            assert!(said(name).contains("it does not begin with Version"), "{name}");
        }
    }

    /// Open, New, an example, a folder and the way back ask Save, Don't save, Cancel as closing does. The two-step banner
    /// ("do this again") is gone, and a path that was not wired to the question refuses and says why, and drops nothing.
    #[test]
    fn leaving_unsaved_work_asks_the_close_question_and_no_banner() {
        let files = [include_str!("state.rs"), include_str!("captures.rs"), include_str!("chip.rs"), include_str!("paper.rs")];
        let code = |s: &str| s.split("#[cfg(test)]").next().unwrap().to_string();
        for f in files {
            let c = code(f);
            for banner in ["repeat this to discard", "do this again", "go back again to discard", "asked_to_close", "or do this again to drop"] {
                assert!(!c.contains(banner), "{banner}");
            }
        }
        let state = code(files[0]);
        for entry in ["pub fn new_drawing", "pub fn open_sample", "pub fn open(&mut self"] {
            let at = state.find(entry).unwrap_or_else(|| panic!("{entry}"));
            assert!(state[at..].lines().take(12).any(|l| l.contains("ask_before_leaving")), "{entry} does not ask");
        }
        assert!(code(files[1]).matches("ask_before_leaving").count() >= 5 && code(files[2]).contains("ask_before_leaving") && code(files[3]).contains("ask_before_leaving"));
    }
}
