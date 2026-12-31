//! A folder of captures from a scope: the limits at the left, the verdicts at the right, the curve of the one that is
//! picked under them, and one press for the report page or the Excel table. `voltage::bench` does the work.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui::{AnyElement, Context, Div, Entity, Focusable, FontWeight, PathPromptOptions, Role, ScrollHandle, SharedString, Window, div, point, prelude::*, px};
use quarter_kit::FollowsFocus;
use quarter_kit::area::{Area, AreaEvent, Tongue};
use quarter_kit::chart::{Chart, Curve, INKS};
use quarter_kit::drafts::{Work, said};
use quarter_kit::input::{Input, InputEvent};
use quarter_kit::inputs::{Inputs, Look};
use quarter_kit::{Kind, button, c, icon, message, small_title};
use quarter_kit::disk::STOPPED;
use quarter_kit::report::{As, keep_if};
use quarter_kit::work::{Job, Signal, run};
use quarter_report::Report;
use voltage::bench::{Answer, Ask, Bench, NotRead, Prints, What};
use voltage::{bench, bench_out, odd, scope};

use crate::state::{Front, Volt};

/// A good capture under the one that is shown. It reads what this page holds, so it is a part of this module.
#[path = "beside.rs"]
pub mod beside;

const HINT: &str = "CH1 max <= 3.6 V\nCH1 mean 3.2..3.4 V\nstart*.csv: CH2 rise time <= 5 us";
const NOT_READ_YET: &str = "The captures are still being read. Press it again when they are on the page.";
/// Added to what was handed over, once it is of an older reading or older limits.
const OLD_HANDOVER: &str = " The folder or the limits changed since: hand over again.";
/// More lines than this are in the report and the table, not on the screen.
const MOST: usize = 400;
/// The height of one line of limits, and the room above the first one in their box.
const LINE: f32 = 20.;
const INSET: f32 = 8.;
/// The box of the limits is never lower than eight lines: six, the one that is typed, and a bar below a long one.
const BOX: f32 = 8. * LINE + 2. * INSET;
/// A message under the box is no higher than this, and is scrolled in it.
const MESSAGE: f32 = 96.;

/// Said when a result without a curve is clicked.
const NO_CURVE: &str = "No curve to show: this result does not come from one channel of a capture that was read.";

/// Said when the files were other ones than those on the page while a result was looked at.
const READ_AGAIN: &str = "The captures in this folder changed, so they were read again. Click the result once more to see its curve.";

/// Said when limits.txt is another one than the one that was read, whoever wrote it.
const LIST_CHANGED: &str = "limits.txt changed on disk";

/// The end of what is said when limits.txt cannot be read, and what is said when it is gone. Neither stays in front once it is
/// read again.
const UNTIL_READ: &str = "Nothing is checked until it can be read.";
const GONE: &str = "limits.txt changed on disk: it is gone or empty now. The limits stay in the box, and Save writes them again.";

/// Stands under the box while limits.txt is being written: what it says now is not known, so nothing passes by the old list.
const BEING_WRITTEN: &str = "limits.txt is being changed by another program. It is read again in a moment, and nothing is checked until then.";

/// Stands under the box while the limits in it are not those of the changed file.
const NOT_THE_FILE: &str = "limits.txt changed on disk since these limits were typed. The results are for the limits in this box, and they are not saved.";

/// Said when setup.txt is not what was read from it, in place of writing it.
const SETUP_CHANGED: &str = "setup.txt changed on disk, so nothing was written. Its new lines are in the boxes, and a box that you typed in stays as you left it. Look at the equipment, the operator, the serial and the company, then press it once more.";

/// Said by Save while one of these three boxes holds something that was not handed over: no other file has a line for them.
const HAND_OVER_KEEPS: &str = "The product, the revision and the condition are not kept yet: press Hand over to keep them.";

/// Every answer with its number in the bench and its row: crossed first, then what was not checked.
fn sorted(b: &Bench) -> Vec<(usize, Option<usize>, quarter_report::Verdict)> {
    let mut v: Vec<_> = bench_out::verdicts(b).into_iter().enumerate().map(|(n, (row, v))| (n, row, v)).collect();
    v.sort_by_key(|v| match v.2.answer { Answer::Crossed => 0, Answer::NotChecked(_) => 1, Answer::Held => 2 });
    v
}

/// The long work of this page. Each has its own place, so that a look at the folder never stops a report.
#[derive(Default)]
pub struct Jobs {
    /// The captures, read for the first time.
    reading: Option<Job>,
    /// The folder looked at again when the window comes back.
    looking: Option<Job>,
    /// The capture of a result that was clicked, summed again.
    checking: Option<Job>,
    /// A report or a handover.
    saving: Option<Job>,
}

/// What the work before a report or a handover found.
enum Step<T> {
    /// The folder is no more what the page shows: this is what it is now.
    Moved(Bench),
    /// setup.txt says something else than when it was read: these three lines and the company.
    Setup((bench::Setup, String)),
    /// setup.txt was written with these lines, and what came after it failed for this reason.
    Half(bench::Setup, String),
    Good(T),
}

/// Sums the folder, or the one capture, again. Nothing when it is still what was read, else the new reading of it.
fn changed(at: &Path, was: &Prints, signal: &Signal) -> Result<Option<Bench>, String> {
    let far = |n, of| signal.far(n, of);
    if bench::prints_on_disk(at, signal.flag(), &far)? == *was {
        return Ok(None);
    }
    bench::read_with(at, signal.flag(), &far).map(Some)
}

/// The begin and the end of a long name: captures differ in their last letters.
fn both_ends(name: &str) -> String {
    shortened(name, 25)
}

/// A name with at most so many characters: a longer one has its begin and its end.
fn shortened(name: &str, most: usize) -> String {
    let c: Vec<char> = name.chars().collect();
    let half = most.saturating_sub(1) / 2;
    if c.len() <= most { name.into() } else { c[..half].iter().chain(&['…']).chain(&c[c.len() - half..]).collect() }
}

pub struct Captures {
    /// Where the limits and the setup lie.
    pub folder: PathBuf,
    /// What is read: that folder, or the one capture in it that was opened by itself.
    pub at: PathBuf,
    limits: Entity<Area>,
    company: Entity<Input>,
    /// Where a channel of math is typed for `voltage-math.txt`.
    math: Entity<Input>,
    /// Which scope and probe, and who measured. They are kept in `setup.txt` beside the captures, with the unit.
    equipment: Entity<Input>,
    operator: Entity<Input>,
    /// The serial of this board, for the handover to Entropy. Empty: the folder names the unit.
    serial: Entity<Input>,
    /// What setup.txt said when it was read or written last, and what this page put into the three boxes itself. A box that holds
    /// something else was typed in or emptied by a person.
    setup: bench::Setup,
    filled: bench::Setup,
    /// The company as setup.txt has it.
    company_was: String,
    /// What stood in these boxes when they were let go with Don't save.
    boxes_let_go: Option<(bench::Setup, String)>,
    /// The board design, such as flight-computer. A serial is unique only inside one product. Optional.
    product: Entity<Input>,
    /// The board's revision, "B", and what it was measured under, "25 C, 5.0 V in". Entropy pools only boards that agree.
    revision: Entity<Input>,
    condition: Entity<Input>,
    /// These three as they were handed over last, and as they were let go with Don't save.
    board_was: [String; 3],
    board_let_go: Option<[String; 3]>,
    /// What was handed over to Entropy last: the file, and what it holds.
    pub handed: Option<String>,
    /// Nothing while the folder is read.
    /// Shared with the work that makes a report of it.
    bench: Option<Arc<Bench>>,
    /// Why the file with the limits cannot be read. They are not saved over it then.
    closed: Option<String>,
    /// Why the limits cannot be used. Nothing is judged then.
    bad: Option<String>,
    /// Lines with a limit that cannot be read, while the others are judged.
    unread: Vec<(usize, String)>,
    /// The line of those that may change the results of the others: no PASS is on the page while there is one.
    doubtful: Option<usize>,
    /// The limits that were checked last without such a line. Its settings are used until the line can be read.
    settled: Option<Ask>,
    /// The text in the box when it was looked at last, and how far the box is scrolled: the line that is typed stays in sight.
    typed: String,
    rolled: ScrollHandle,
    /// The text of limits that were let go with Don't save.
    let_go: Option<String>,
    /// The chart of the captures. A run of the drawing behind this page has its own, and can never repaint this one.
    chart: Entity<Chart>,
    saved: String,
    /// What limits.txt said before it was gone or empty. While the box still says the same, nobody typed since: the next list
    /// goes into the box. It counts as not saved all the same, for the box may hold the only copy.
    last: Option<String>,
    /// The row of the bench whose curve is shown.
    picked: Option<usize>,
    /// The verdict that was clicked, by its number in the bench. The chart then shows the place that decided it. None: the
    /// whole curve of the row.
    clicked: Option<usize>,
    /// Why the captures could not be read again. No curve is shown then: it may be the one of an old file.
    lost: Option<String>,
    /// These limits were typed against an older file: the next save says so first.
    behind: bool,
    /// The time and the size of limits.txt when it was read last.
    list: Inputs,
    /// limits.txt changed at the last look of the clock and may still be written.
    moving: bool,
    /// limits.txt could not be opened at the last look, as when another program holds it. The next look tries again.
    again: bool,
    /// The table that shows which capture is different, in place of the results.
    odd: Option<odd::Table>,
}

/// Nobody typed since limits.txt was read: the box says what stands in the file, or what stood there before it was gone.
fn untouched(text: &str, saved: &str, last: Option<&str>) -> bool {
    bench::is_saved(text, saved) || last.is_some_and(|l| bench::is_saved(text, l))
}

impl Captures {
    /// One capture was opened, and not its folder.
    pub fn alone(&self) -> bool {
        self.at != self.folder
    }

    /// What is open, for the title of the window.
    pub fn name(&self) -> String {
        self.at.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
    }

    pub fn dress(&self, t: &quarter_shell::theme::Theme, cx: &mut Context<Volt>) {
        self.limits.update(cx, |i, _| i.theme = t.clone());
        self.company.update(cx, |i, _| i.theme = t.clone());
        self.math.update(cx, |i, _| i.theme = t.clone());
        for i in [&self.equipment, &self.operator, &self.serial, &self.product, &self.revision, &self.condition] {
            i.update(cx, |i, _| i.theme = t.clone());
        }
    }

    pub fn dirty(&self, cx: &gpui::App) -> bool {
        self.limits_differ(cx) && self.let_go.as_deref() != Some(self.limits.read(cx).text())
    }

    /// limits.txt does not say what the box says, also after Don't save: a Save that is pressed writes it.
    fn limits_differ(&self, cx: &gpui::App) -> bool {
        !bench::is_saved(self.limits.read(cx).text(), &self.saved)
    }

    /// What is said under the box of the limits: which line is wrong, and first what that does to the results.
    fn message(&self) -> Option<String> {
        if self.waits(&self.typed) {
            return Some(BEING_WRITTEN.into());
        }
        if let Some(e) = &self.bad {
            return Some(format!("Nothing is checked until this is fixed: {e}."));
        }
        let Some((n, e)) = self.unread.iter().find(|u| self.doubtful.is_none_or(|d| d == u.0)) else {
            return (self.behind && !bench::is_saved(&self.typed, &self.saved)).then(|| NOT_THE_FILE.into());
        };
        // Without a result there are no other ones to speak of, as with the first line that a person types.
        if self.bench.as_ref().is_some_and(|b| b.verdicts.is_empty()) {
            return Some(format!("Line {n} was not read, so nothing is checked yet. Reason: {e}."));
        }
        Some(match self.doubtful {
            Some(_) => format!("Line {n} was not read. It may change the other results, so none of them is a PASS. They are as of the last complete limits. Reason: {e}."),
            None => format!("Line {n} was not read. The other lines are checked. Reason: {e}."),
        })
    }

    /// The limits in the box are those of the file, and the file is being written. Typed limits do not wait for it.
    fn waits(&self, text: &str) -> bool {
        self.moving && untouched(text, &self.saved, self.last.as_deref())
    }

    /// Limits typed here that are not in limits.txt.
    pub fn work(&self, cx: &gpui::App) -> Option<Work> {
        let text = self.limits.read(cx).text();
        // Its file is gone and nobody typed since: the draft then says that the file held this text, see `Draft::typed`.
        let was = if self.last.as_deref().is_some_and(|l| bench::is_saved(text, l)) { text.to_string() } else { self.saved.replace("\r\n", "\n") };
        self.dirty(cx).then(|| Work { file: self.folder.join(bench::LIMITS), text: text.to_string(), was })
    }

    /// Don't save: these limits, as they stand, are no more asked about. Typing again asks again.
    pub fn let_go(&mut self, cx: &gpui::App) {
        self.let_go = Some(self.limits.read(cx).text().to_string());
        self.boxes_let_go = Some(self.boxes(cx));
        self.board_let_go = Some(self.board(cx));
    }

    /// The equipment, the operator, the serial and the company as they stand in their boxes.
    fn boxes(&self, cx: &gpui::App) -> (bench::Setup, String) {
        (self.three(cx), self.company.read(cx).text().trim().to_string())
    }

    /// A person typed in one of these boxes, and setup.txt does not have it. Also after Don't save: a Save that is pressed writes it.
    fn boxes_differ(&self, cx: &gpui::App) -> bool {
        let now = self.boxes(cx);
        now.0 != self.filled || now.1 != self.company_was
    }

    /// The same for the question: what was let go is not asked about again.
    pub fn boxes_typed(&self, cx: &gpui::App) -> bool {
        self.boxes_differ(cx) && self.boxes_let_go.as_ref() != Some(&self.boxes(cx))
    }

    /// The product, the revision and the condition as they stand in their boxes. Only a handover keeps them.
    fn board(&self, cx: &gpui::App) -> [String; 3] {
        [&self.product, &self.revision, &self.condition].map(|i| i.read(cx).text().trim().to_string())
    }

    /// A person typed in one of these three, and it was neither handed over nor let go.
    pub fn board_typed(&self, cx: &gpui::App) -> bool {
        let now = self.board(cx);
        now != self.board_was && self.board_let_go.as_ref() != Some(&now)
    }

    /// Every box of one line: its name in a draft, and what is kept of it.
    fn lines(&self) -> [(&'static str, &Entity<Input>, &String); 7] {
        let [product, revision, condition] = &self.board_was;
        [("Equipment", &self.equipment, &self.filled.equipment), ("Operator", &self.operator, &self.filled.operator), ("Unit", &self.serial, &self.filled.unit), ("Company", &self.company, &self.company_was), ("Product", &self.product, product), ("Revision", &self.revision, revision), ("Condition", &self.condition, condition)]
    }

    /// What setup.txt says, for a draft of the boxes: it tells whether the file is another one since.
    fn setup_text(&self) -> String {
        format!("{}Company: {}\n", self.setup.text(), self.company_was)
    }

    /// What was typed in the boxes and is in no file, a line for each box that was typed in or emptied.
    pub fn box_work(&self, cx: &gpui::App) -> Option<Work> {
        if !self.boxes_typed(cx) && !self.board_typed(cx) {
            return None;
        }
        let typed = |(name, i, was): (&str, &Entity<Input>, &String)| Some(i.read(cx).text().trim()).filter(|now| *now != was.as_str()).map(|now| format!("{name}: {now}\n"));
        Some(Work { file: self.folder.join(bench::SETUP), text: self.lines().into_iter().filter_map(typed).collect(), was: self.setup_text() })
    }

    /// What was handed over before stands in the boxes again: a retest keeps its serial, and so stays the same board. A box
    /// that the person typed in meanwhile is left alone. When setup.txt has a serial it stands, for a report that was saved after
    /// the handover can have corrected it. When the two differ, the answer says so.
    fn fill(&mut self, h: &quarter_link::handover::Handover, cx: &mut Context<Volt>) -> Option<String> {
        let unit = self.setup.unit.clone();
        let serial = h.serial.as_ref().filter(|_| unit.is_empty());
        for (i, was) in [(&self.serial, serial), (&self.product, h.product.as_ref()), (&self.revision, h.revision.as_ref()), (&self.condition, h.condition.as_ref())] {
            if let Some(w) = was
                && i.read(cx).text().is_empty()
            {
                i.update(cx, |i, cx| i.set(w, cx));
            }
        }
        self.board_was = [&h.product, &h.revision, &h.condition].map(|w| w.as_deref().unwrap_or_default().trim().to_string());
        // Nobody typed it, so a serial that setup.txt gets later goes over it.
        if let Some(s) = serial.filter(|s| self.serial.read(cx).text() == s.as_str()) {
            self.filled.unit.clone_from(s);
        }
        h.serial.as_ref().filter(|s| !unit.is_empty() && s.as_str() != unit).map(|s| format!("The serial is {unit} in setup.txt, and the last handover was of {s}. Check the serial before you hand over."))
    }

    /// The equipment, the operator and the serial as they stand in their boxes.
    fn three(&self, cx: &gpui::App) -> bench::Setup {
        let text = |i: &Entity<Input>| i.read(cx).text().trim().to_string();
        bench::Setup { equipment: text(&self.equipment), operator: text(&self.operator), unit: text(&self.serial) }
    }

    /// Takes in what setup.txt says now, its three lines and the company. What a person typed stays in its box.
    fn take_setup(&mut self, (now, company): (bench::Setup, String), cx: &mut Context<Volt>) {
        if company != self.company_was {
            if self.company.read(cx).text().trim() == self.company_was {
                self.company.update(cx, |i, cx| i.set(&company, cx));
            }
            self.company_was = company;
        }
        let was = self.three(cx);
        let new = was.follow(&self.filled, &self.setup, &now);
        for (i, was, new) in [(&self.equipment, &was.equipment, &new.equipment), (&self.operator, &was.operator, &new.operator), (&self.serial, &was.unit, &new.unit)] {
            if was != new {
                i.update(cx, |i, cx| i.set(new, cx));
            }
        }
        self.filled = self.filled.follow(&self.filled, &self.setup, &now);
        self.setup = now;
    }

    /// setup.txt holds the three lines as they were handed in here.
    fn setup_kept(&mut self, now: bench::Setup) {
        (self.setup, self.filled) = (now.clone(), now);
    }
}

/// A table by its name. Whether it is a capture, a parts list or waves is seen when it is read.
pub fn is_table(f: &Path) -> bool {
    f.extension().is_some_and(|e| e.eq_ignore_ascii_case("csv") || e.eq_ignore_ascii_case("tsv"))
}

/// A file as a scope saves it: Tektronix .isf, or a Rigol or Keysight .bin, which is told from a firmware image by its
/// first two bytes. Also one that Voltage does not read: its folder opens and says so.
pub fn is_scope_file(f: &Path) -> bool {
    let name = f.file_name().unwrap_or_default().to_string_lossy();
    if !f.is_file() {
        return false;
    }
    let mut head = [0u8; 2];
    voltage::isf::is_isf(&name) || voltage::sealed::by_name(&name).is_some() || voltage::binwave::is_bin(&name) && std::fs::File::open(f).and_then(|mut x| std::io::Read::read_exact(&mut x, &mut head)).is_ok() && matches!(&head, b"AG" | b"RG")
}

impl Volt {
    /// A folder with tables or scope files and no design in it.
    pub fn is_captures(f: &Path) -> bool {
        let Ok(d) = std::fs::read_dir(f) else { return false };
        let mut tables = false;
        for p in d.flatten().map(|f| f.path()) {
            if quarter_chip::language(&p).is_some() {
                return false;
            }
            tables |= is_table(&p) || is_scope_file(&p);
        }
        tables
    }

    pub fn ask_captures(&mut self, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions { files: false, directories: true, multiple: false, prompt: Some("Open".into()) });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(p))) = rx.await
                && let Some(f) = p.first()
            {
                this.update(cx, |s, cx| {
                    // Asked here and not before the dialog: who cancels it keeps everything.
                    let again = f.clone();
                    if s.ask_before_leaving(cx, move |s, cx| s.open_captures(&again, cx)) {
                        return;
                    }
                    if s.may_leave(cx) {
                        s.open_captures(f, cx);
                    }
                })
                .ok();
            }
        })
        .detach();
    }

    /// Opens the five boards where they were written before; the first time it asks where to, writes them there, one
    /// folder each, and opens the first. The page says what to do next.
    pub fn ask_boards_sample(&mut self, cx: &mut Context<Self>) {
        if let Some(f) = quarter_link::cards_dir().and_then(|c| sample_there(&c)) {
            if self.ask_before_leaving(cx, |s, cx| s.ask_boards_sample(cx)) {
                return;
            }
            if self.may_leave(cx) {
                self.open_captures(&f.join("board-01"), cx);
                self.say(format!("The five boards are in {}, one folder each. Check each board, give it a serial and press Hand over. Then in Entropy, press Boards from Voltage.", f.display()), true, cx);
            }
            return;
        }
        let rx = cx.prompt_for_paths(PathPromptOptions { files: false, directories: true, multiple: false, prompt: Some("Save the five boards here".into()) });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(p))) = rx.await
                && let Some(p) = p.first()
            {
                this.update(cx, |s, cx| match voltage::boards_sample::put(p) {
                    // Put in place; asked, and then once more, which finds it there.
                    Ok(_) if s.ask_before_leaving(cx, |s, cx| s.ask_boards_sample(cx)) => {}
                    Ok(f) if s.may_leave(cx) => {
                        if let Some(cards) = quarter_link::cards_dir() {
                            quarter_link::handover::remember_boards(&cards, &f);
                        }
                        s.open_captures(&f.join("board-01"), cx);
                        s.say(format!("Five boards are in {}, one folder each. Check each board, give it a serial and press Hand over. Then in Entropy, pick the parent folder, one folder per board.", f.display()), true, cx);
                    }
                    Ok(_) => {}
                    Err(e) => s.say(e, false, cx),
                })
                .ok();
            }
        })
        .detach();
    }

    /// Asks where to, and writes the four made-up captures there as a folder of their own.
    /// The sample of captures opens at once, from a folder of its own in the temporary folder: no dialog asks where
    /// first (first ten minutes, item 2). Save puts the limits wherever the person likes.
    pub fn ask_captures_sample(&mut self, cx: &mut Context<Self>) {
        let at = std::env::temp_dir().join("quarter-voltage-captures-sample");
        let _ = std::fs::create_dir_all(&at);
        match voltage::captures_sample::put(&at) {
            Ok(_) if self.ask_before_leaving(cx, |s, cx| s.ask_captures_sample(cx)) => {}
            Ok(f) if self.may_leave(cx) => self.open_captures(&f, cx),
            Ok(_) => {}
            Err(e) => self.say(e, false, cx),
        }
    }

    /// Opens a folder of captures, or one capture by itself: it is measured and held against the limits beside it, and the
    /// other files of its folder are left alone.
    pub fn open_captures(&mut self, at: &Path, cx: &mut Context<Self>) {
        // A file that was opened before this and is still being read does not come up over it.
        self.captures_opened += 1;
        self.capture_spectrum = None;
        self.spectra.clear();
        let folder = bench::folder_of(at);
        // Before it is read: a change while it is read is then seen as one.
        let list = Inputs::of([folder.join(bench::LIMITS)]);
        let read = bench::read_list(folder);
        let again = matches!(read, Err(NotRead::NotOpened(_)));
        let (text, closed) = match read { Ok(t) => (t, None), Err(e) => (String::new(), Some(e.words())) };
        let theme = self.theme.clone();
        let limits = cx.new(|cx| Area::new(&text, HINT, Tongue::Plain, theme.clone(), cx));
        cx.subscribe(&limits, |s: &mut Self, _, e, cx| {
            if matches!(e, AreaEvent::Changed) {
                s.show_typed_line(cx);
                s.outdate_handover();
            }
            if matches!(e, AreaEvent::Changed | AreaEvent::Run) {
                s.touched();
                s.judge(cx);
            }
        })
        .detach();
        let field = |hint: &str, was: Option<String>, cx: &mut Context<Self>| {
            let i = cx.new(|cx| Input::new(hint, theme.clone(), cx));
            // What is typed is kept for a crash, as the limits are: see `Volt::unsaved_work`.
            cx.subscribe(&i, |_: &mut Self, _, e, cx| if matches!(e, InputEvent::Changed) { cx.notify() }).detach();
            if let Some(w) = was {
                i.update(cx, |i, cx| i.set(&w, cx));
            }
            i
        };
        let (setup, company_was) = bench::read_lines(folder).unwrap_or_default();
        let some = |t: &str| Some(t.to_string()).filter(|t| !t.is_empty());
        let company = field("Company name on the report", some(&company_was), cx);
        let equipment = field("Equipment, such as Rigol DS1054Z, probe PP510", some(&setup.equipment), cx);
        let operator = field("Operator", some(&setup.operator), cx);
        let serial = field("Serial, such as SN-0003", some(&setup.unit), cx);
        let product = field("Product, such as flight-computer", None, cx);
        let revision = field("Revision, such as B", None, cx);
        let condition = field("Condition, such as 25 C, 5.0 V in", None, cx);
        let math = cx.new(|cx| Input::new("New channel: P = CH1 * CH2", theme.clone(), cx));
        cx.subscribe(&math, |s: &mut Self, _, e, cx| {
            if matches!(e, InputEvent::Enter { .. }) {
                s.add_math(cx);
            }
        })
        .detach();
        let chart = cx.new(|cx| Chart::new(self.theme.clone(), cx));
        cx.observe(&chart, |_, _, cx| cx.notify()).detach();
        let (settled, typed) = (bench::limits(&text).ok(), text.replace("\r\n", "\n"));
        self.captures = Some(Captures { math, doubtful: None, settled, typed, rolled: ScrollHandle::new(), folder: folder.into(), at: at.into(), limits, company, equipment, operator, serial, filled: setup.clone(), setup, company_was, boxes_let_go: None, product, revision, condition, board_was: Default::default(), board_let_go: None, handed: None, bench: None, bad: closed.clone(), unread: vec![], closed, saved: text, last: None, picked: None, clicked: None, lost: None, let_go: None, chart, behind: false, list, moving: false, again, odd: None });
        (self.notice, self.sums) = (None, None);
        self.keep_for_next();
        self.bring_back_limits(cx);
        self.bring_back_boxes(cx);
        self.touched();
        // A report of the folder before goes on; what was read for it does not.
        (self.capture_jobs.looking, self.capture_jobs.checking) = (None, None);
        let dir = at.to_path_buf();
        let at = dir.clone();
        run(self, |s| &mut s.capture_jobs.reading, "Reading the captures", cx, move |signal| {
            let b = bench::read_with(&at, signal.flag(), &|n, of| signal.far(n, of));
            // This sums every file that the handover names, so it is no work for the window.
            let before = if signal.stopped() || at.is_file() { None } else { quarter_link::handover::read(&quarter_link::handover::place(&at, "measured")).ok() };
            (b, before)
        }, move |s, (b, before), cx| {
            // Another folder may have been opened since.
            let Some(k) = s.captures.as_mut().filter(|k| k.at == dir) else { return };
            match b {
                Ok(b) => {
                    // setup.txt once more: it can have been locked when the boxes were filled, or been changed or saved since.
                    if let Ok(now) = bench::read_lines(&k.folder) {
                        k.take_setup(now, cx);
                    }
                    k.bench = Some(Arc::new(b));
                    let differs = before.and_then(|r| {
                        k.handed = Some(handed_as_read(&r));
                        k.fill(&r.handover, cx)
                    });
                    s.judge(cx);
                    // Only what opens here again: a folder with a design in it opens as that design.
                    if dir.is_file() || Self::is_captures(&dir) {
                        s.remember(&dir);
                    }
                    if let Some(e) = differs {
                        // That limits came back is said once, and stays in front of this.
                        let first = s.notice.take().map(|n| n.0 + " ").unwrap_or_default();
                        s.say(first + &e, false, cx);
                    }
                }
                Err(e) => {
                    s.drop_captures(cx);
                    s.say(format!("{e}."), false, cx);
                }
            }
        });
    }

    /// The page goes and nobody was asked about its limits and its boxes: what was typed there is kept, and is back when the
    /// folder is opened again.
    fn drop_captures(&mut self, cx: &mut Context<Self>) {
        let Some(k) = self.captures.take() else { return };
        for w in [k.work(cx), k.box_work(cx)].into_iter().flatten() {
            self.drafts.leave(w);
        }
    }

    /// Stop while the captures are read. Nothing of them is shown: some of the files are not the folder.
    fn stop_reading(&mut self, cx: &mut Context<Self>) {
        if self.capture_jobs.reading.take().is_some() {
            self.drop_captures(cx);
            self.say("Not checked: reading the captures was stopped.", false, cx);
        }
    }

    /// Stop while a report or a handover is made. One that is being written is not stopped, and says so itself.
    fn stop_saving(&mut self, cx: &mut Context<Self>) {
        if self.capture_jobs.saving.as_ref().is_some_and(Job::stop) {
            self.capture_jobs.saving = None;
            self.say("Stopped. Nothing was written.", false, cx);
        }
    }

    /// Looks at limits.txt when the window comes back and before a report: an agent or an editor may have written it. Where nobody
    /// typed since, the new list comes into the box and everything is held against it, so that no PASS of the old one stays. What was
    /// typed and not saved is never replaced: it stays, the results are for it, and that is said. None: there is nothing new.
    fn look_at_limits(&mut self, cx: &mut Context<Self>) -> Option<String> {
        let k = self.captures.as_mut()?;
        if k.list.look_now() == Look::Same && !k.again {
            return None;
        }
        self.read_limits_again(cx)
    }

    /// The look of the clock at limits.txt, while the captures are in front. When it changed, nothing passes by the old list any
    /// more, and it is read as soon as nobody writes it: at the next look at which it is the same.
    pub fn look_at_list(&mut self, cx: &mut Context<Self>) {
        if self.front() != Front::Captures {
            return;
        }
        let Some(k) = &mut self.captures else { return };
        match k.list.look() {
            Look::Same if !k.again => {}
            Look::Moving(_) => {
                if !std::mem::replace(&mut k.moving, true) {
                    self.judge(cx);
                    cx.notify();
                }
            }
            Look::Same | Look::Settled(_) => {
                if let Some(said) = self.read_limits_again(cx) {
                    self.say_of_limits(&said, cx);
                }
            }
        }
    }

    /// Why a report was not saved is said once, and stays in front of this.
    fn say_of_limits(&mut self, said: &str, cx: &mut Context<Self>) {
        let first = self.notice.take().filter(|n| !n.1 && n.0.starts_with("Not saved")).map(|n| n.0 + " ").unwrap_or_default();
        self.say(first + said, false, cx);
    }

    /// Reads limits.txt again and holds everything against it. What to say of it: see [`Volt::look_at_limits`].
    fn read_limits_again(&mut self, cx: &mut Context<Self>) -> Option<String> {
        let k = self.captures.as_mut()?;
        let waited = std::mem::take(&mut k.moving);
        let now = bench::read_list(&k.folder);
        // One that another program holds is tried again at the next look. One that is no text is not, until it changes.
        k.again = matches!(now, Err(NotRead::NotOpened(_)));
        // Only a file that was opened can say something else than before.
        let other = match &now { Ok(n) => *n != k.saved, Err(e) => !matches!(e, NotRead::NotOpened(_)) };
        let now = now.map_err(NotRead::words);
        // Nothing new: the same list, or the same reason for none.
        let as_before = match &now { Ok(_) => !other && k.closed.is_none(), Err(e) => k.closed.as_ref() == Some(e) };
        if as_before {
            if waited {
                self.judge(cx);
                cx.notify();
            }
            return None;
        }
        let text = k.limits.read(cx).text().to_string();
        let typed = !untouched(&text, &k.saved, k.last.as_deref());
        let was_closed = k.closed.is_some();
        let said = match now {
            Err(e) => {
                let said = format!("{e}. {UNTIL_READ}");
                k.closed = Some(e);
                Some(said)
            }
            // It says what the box says, as after a save in another window.
            Ok(n) if bench::is_saved(&text, &n) => {
                (k.saved, k.last, k.closed, k.behind) = (n, None, None, false);
                None
            }
            // It could not be read for a while, and nobody changed it. What was typed is still against this list.
            Ok(_) if !other => {
                k.closed = None;
                None
            }
            // Gone or emptied. The list in the box may be the only one that is left.
            Ok(n) if n.trim().is_empty() && !text.trim().is_empty() => {
                let was = std::mem::replace(&mut k.saved, n);
                if !was.trim().is_empty() {
                    k.last = Some(was);
                }
                (k.closed, k.behind) = (None, false);
                Some(GONE.to_string())
            }
            Ok(n) if typed => {
                (k.saved, k.last, k.closed, k.behind) = (n, None, None, true);
                Some(format!("{LIST_CHANGED}. What you typed is not saved and stays in the box, and the results are for it."))
            }
            Ok(n) => {
                k.limits.update(cx, |a, cx| a.load(&n, cx));
                (k.settled, k.let_go, k.closed, k.behind) = (bench::limits(&n).ok(), None, None, false);
                (k.saved, k.last) = (n, None);
                // The list before this one may be kept for a crash since its file was gone. Nobody typed it.
                let file = k.folder.join(bench::LIMITS);
                if self.drafts.holds(&file) {
                    self.drafts.done(&file);
                }
                Some(if was_closed { "limits.txt can be read again. The results are for the limits in it.".to_string() } else { format!("{LIST_CHANGED}, so it was read again. The results are for the new limits.") })
            }
        };
        // What was said of the file before is not true any more.
        if said.is_none() && self.notice.as_ref().is_some_and(|n| n.0.ends_with(UNTIL_READ) || n.0.ends_with(GONE)) {
            self.notice = None;
        }
        if other {
            self.outdate_handover();
        }
        self.keep_for_next();
        self.judge(cx);
        cx.notify();
        said
    }

    /// Looks at the folder again when the window comes back: a scope or an agent may have saved into it. It is summed, and
    /// read only when it is another one. The typed limits stay.
    pub fn look_at_captures(&mut self, cx: &mut Context<Self>) {
        if let Some(said) = self.look_at_limits(cx) {
            self.say_of_limits(&said, cx);
        }
        let Some((dir, was)) = self.captures.as_ref().and_then(|k| Some((k.at.clone(), bench::prints(k.bench.as_ref()?)))) else { return };
        let at = dir.clone();
        run(self, |s| &mut s.capture_jobs.looking, "Looking at the folder", cx, move |signal| changed(&at, &was, signal), move |s, new, cx| {
            s.looked(&dir, new, false, cx);
        });
    }

    /// After a click on a result: its capture is summed again, away from the window. When it is no more the file that was read,
    /// or is gone, the folder is read again, so that its old curve never stays as the new one.
    fn check_capture(&mut self, row: usize, cx: &mut Context<Self>) {
        let Some(k) = &self.captures else { return };
        let Some(f) = k.bench.as_ref().and_then(|b| b.files.get(b.rows.get(row)?.file)) else { return };
        let (dir, file, was) = (k.at.clone(), k.folder.join(&f.name), f.sha256.clone());
        let at = dir.clone();
        run(self, |s| &mut s.capture_jobs.checking, "Checking that the capture is the same", cx, move |signal: &Signal| -> Result<Option<Bench>, String> {
            let now = quarter_report::door::print(&file, voltage::csv::LARGEST_CAPTURE, signal.flag(), &|_| {});
            if signal.stopped() || now.is_ok_and(|p| p.sha256 == was) {
                return Ok(None);
            }
            bench::read_with(&at, signal.flag(), &|n, of| signal.far(n, of)).map(Some)
        }, move |s, new, cx| s.looked(&dir, new, true, cx));
    }

    /// What a look at the files found: nothing new, a new reading, or why they cannot be read any more. `asked`: a result was
    /// clicked for it, so a new reading is said. It lets go of the click.
    fn looked(&mut self, dir: &Path, new: Result<Option<Bench>, String>, asked: bool, cx: &mut Context<Self>) {
        let Some(k) = self.captures.as_mut().filter(|k| k.at == dir) else { return };
        let asked = asked || k.clicked.is_some();
        k.lost = new.as_ref().err().map(|e| e.trim_end_matches('.').to_string());
        if let Ok(Some(b)) = new
            && self.take_captures(dir, b, cx)
            && asked
        {
            // Why a good capture was not marked, or why comparing stopped, is said once. It stays in front of this.
            let first = self.notice.take().filter(|n| (beside::says_why(&n.0) || n.0.contains(LIST_CHANGED)) && !n.0.ends_with(READ_AGAIN)).map(|n| n.0 + " ");
            self.say(first.unwrap_or_default() + READ_AGAIN, false, cx);
        }
        cx.notify();
    }

    /// Takes a new reading in place of the one on show, when the files are other ones. True when it did.
    fn take_captures(&mut self, dir: &Path, new: Bench, cx: &mut Context<Self>) -> bool {
        let Some(k) = self.captures.as_mut().filter(|k| k.at == dir) else { return false };
        if k.bench.as_ref().is_none_or(|old| bench::prints(old) == bench::prints(&new)) {
            return false;
        }
        (k.bench, k.picked, k.lost) = (Some(Arc::new(new)), None, None);
        self.outdate_handover();
        self.judge(cx);
        cx.notify();
        true
    }

    /// What the page says was handed over is not what it shows any more.
    fn outdate_handover(&mut self) {
        if let Some(h) = self.captures.as_mut().and_then(|k| k.handed.as_mut()).filter(|h| !h.ends_with("hand over again.")) {
            h.push_str(OLD_HANDOVER);
        }
    }

    /// What came of the work before a report or a handover. None, with a message, when it cannot go on: the folder is no more
    /// what the page shows, or something could not be read.
    fn unmoved<T>(&mut self, dir: &Path, out: Result<Step<T>, String>, cx: &mut Context<Self>) -> Option<T> {
        match out {
            Ok(Step::Good(t)) => return Some(t),
            Ok(Step::Moved(b)) => {
                self.take_captures(dir, b, cx);
                self.say("The captures in this folder changed, so they were read again and nothing was written. Look at the results, then press it once more.", false, cx);
            }
            Ok(Step::Setup(now)) => {
                if let Some(k) = self.captures.as_mut().filter(|k| k.at == dir) {
                    k.take_setup(now, cx);
                }
                self.say(SETUP_CHANGED, false, cx);
            }
            Ok(Step::Half(setup, e)) => {
                if let Some(k) = self.captures.as_mut().filter(|k| k.at == dir) {
                    k.setup_kept(setup);
                }
                self.say(format!("{}.", e.trim_end_matches('.')), false, cx);
            }
            Err(e) => self.say(format!("{}.", e.trim_end_matches('.')), false, cx),
        }
        None
    }

    /// One report or handover at a time: a second one would stop the first.
    fn still_saving(&mut self, cx: &mut Context<Self>) -> bool {
        let busy = self.capture_jobs.saving.is_some();
        if busy {
            self.say("The last report or handover is still being made. Wait for it, or stop it.", false, cx);
        }
        busy
    }

    /// Holds everything against the limits as they stand, with every key. A line that cannot be read leaves the results of
    /// the others, and no PASS that it could have changed: see [`bench::typing`].
    fn judge(&mut self, cx: &mut Context<Self>) {
        let Some(k) = &mut self.captures else { return };
        // While a report is made of the reading this holds a copy of its own, and the report stays as it was asked for.
        let Some(b) = k.bench.as_mut().map(Arc::make_mut) else { return };
        let text = k.limits.read(cx).text().to_string();
        // A file that ends inside its last line may be cut off, and then that line can pass too easily: the command refuses it
        // too, also after the file is gone. Once the person typed in the box, or saved it, the list is theirs.
        let waits = (k.moving && untouched(&text, &k.saved, k.last.as_deref())).then(|| BEING_WRITTEN.trim_end_matches('.').to_string());
        let open = waits.or_else(|| k.closed.clone()).or_else(|| bench::last_limit_open(&text).err().filter(|_| bench::same_limits(&text, &k.saved) || k.last.as_deref().is_some_and(|l| bench::same_limits(&text, l))));
        let checked = match open {
            Some(e) => {
                b.unread.clear();
                b.hold(Ask::default());
                Err(e)
            }
            None => bench::typing::hold(b, &text, &mut k.settled),
        };
        (k.bad, k.unread, k.doubtful) = match checked {
            Ok(l) => (None, l.unread, l.doubtful),
            Err(e) => (Some(e), vec![], None),
        };
        k.typed = text;
        // The verdicts are other ones now, so none of them is clicked.
        k.clicked = None;
        // The files, their units and their probes can be other ones too.
        if let Some(o) = &k.odd {
            let again = odd::table(b, &o.channel, o.what);
            k.odd = Some(again);
        }
        let first = sorted(b).first().and_then(|v| v.1).or((!b.rows.is_empty()).then_some(0));
        if k.picked.is_none() {
            k.picked = first;
        }
        self.show_capture(cx);
    }

    /// A click on a verdict, by its number in the bench: its curve, the second one when it is of two signals, and a cursor at
    /// each place that decided it.
    fn pick_verdict(&mut self, n: usize, cx: &mut Context<Self>) {
        let Some(k) = &mut self.captures else { return };
        let Some(v) = k.bench.as_ref().and_then(|b| b.verdicts.get(n)) else { return };
        // A rail of the power budget has no row of its own: its value was read in the other one.
        let Some(row) = v.row.or(v.other) else { return self.say(NO_CURVE, false, cx) };
        (k.picked, k.clicked) = (Some(row), Some(n));
        if self.notice.as_ref().is_some_and(|n| n.0 == NO_CURVE || n.0.ends_with(READ_AGAIN)) {
            self.notice = None;
        }
        self.show_capture(cx);
        self.check_capture(row, cx);
    }

    /// A click on a line of one channel: its whole curve.
    fn pick_row(&mut self, i: usize, cx: &mut Context<Self>) {
        if let Some(k) = &mut self.captures {
            (k.picked, k.clicked) = (Some(i), None);
        }
        if self.notice.as_ref().is_some_and(|n| n.0 == NO_CURVE) {
            self.notice = None;
        }
        self.show_capture(cx);
        self.check_capture(i, cx);
    }

    /// The table that shows which capture is different from the others, or back to the results. It begins with the channel whose
    /// curve is on show.
    fn turn_odd(&mut self, cx: &mut Context<Self>) {
        let Some(k) = &mut self.captures else { return };
        let Some(b) = &k.bench else { return };
        k.odd = match k.odd {
            Some(_) => None,
            None => k.picked.and_then(|i| b.rows.get(i)).or(b.rows.first()).map(|r| odd::table(b, &r.channel, What::Highest)),
        };
        cx.notify();
    }

    /// The same table for another channel or another measurement.
    fn pick_odd(&mut self, channel: &str, what: What, cx: &mut Context<Self>) {
        let Some(k) = &mut self.captures else { return };
        if let Some(b) = &k.bench {
            k.odd = Some(odd::table(b, channel, what));
        }
        cx.notify();
    }

    /// Begins a limit on what the table shows, at the end of the box. The number is for the person: none is proposed.
    fn start_limit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((area, line, unit)) = self.captures.as_ref().and_then(|k| k.odd.as_ref().map(|o| (k.limits.clone(), odd::limit_line(&o.channel, o.what, &o.unit), o.unit.clone()))) else { return };
        let line = match line {
            Ok(l) => l,
            Err(e) => return self.say(format!("{e}."), false, cx),
        };
        let text = odd::with_line(area.read(cx).text(), &line);
        // As one step, so that Undo takes it back. The cursor is at its end.
        area.update(cx, |a, cx| a.set_by_automation(&text, cx));
        let focus = area.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        let number = if unit.is_empty() { "the number with its unit".to_string() } else { format!("the number in {unit}") };
        self.say(format!("The last line of the limits is begun. Type the rest of it: <= or >=, then {number}."), true, cx);
    }

    /// Scrolls the box of the limits so far that the line that was typed in is in sight.
    fn show_typed_line(&mut self, cx: &mut Context<Self>) {
        let Some(k) = &mut self.captures else { return };
        let now = k.limits.read(cx).text().to_string();
        let (first, last) = typed_lines(&k.typed, &now);
        k.typed = now;
        let (room, at) = (f32::from(k.rolled.bounds().size.height), k.rolled.offset());
        // Nothing is drawn yet.
        if room <= 0. {
            return;
        }
        // The same key can bring a message under the box, which makes the box lower.
        let room = (room - MESSAGE - INSET).max(BOX);
        let (top, low, seen) = (first as f32 * LINE, (last + 1) as f32 * LINE + 2. * INSET, -f32::from(at.y));
        let to = if low > seen + room { low - room } else { seen.min(top) };
        k.rolled.set_offset(point(at.x, px(-to)));
    }

    /// Keeps the limits that this folder has in its file, for the next folder that has none.
    fn keep_for_next(&mut self) {
        let Some(k) = &self.captures else { return };
        if bench::limits(&k.saved).is_ok_and(|a| !a.limits.all.is_empty()) {
            self.limits_before = Some((k.folder.clone(), k.saved.trim_start_matches('\u{feff}').to_string()));
        }
    }

    /// The folder whose limits can be used here: this one has none, and nothing is typed.
    fn before(&self, k: &Captures, cx: &gpui::App) -> Option<String> {
        let (folder, _) = self.limits_before.as_ref().filter(|_| k.closed.is_none() && k.saved.trim().is_empty() && k.limits.read(cx).text().trim().is_empty())?;
        let name = |f: &Path| f.file_name().unwrap_or_default().to_string_lossy().to_string();
        // Two folders can have one name, such as captures: then the folder that it is in is named too.
        Some(match folder.parent() {
            Some(p) if name(folder) == name(&k.folder) => both_ends(&format!("{}/{}", name(p), name(folder))),
            _ => both_ends(&name(folder)),
        })
    }

    /// Writes the limits of the folder before into the empty box, when a person asks for it. No file is written.
    fn use_limits_before(&mut self, cx: &mut Context<Self>) {
        let Some(name) = self.captures.as_ref().and_then(|k| self.before(k, cx)) else { return };
        let (Some(k), Some((_, text))) = (&mut self.captures, &self.limits_before) else { return };
        k.limits.update(cx, |a, cx| a.set(text, cx));
        self.outdate_handover();
        self.touched();
        self.judge(cx);
        self.say(format!("The limits from {name} are used here. Click Save to keep them in this folder."), true, cx);
    }

    /// The curve of the channel that is picked, in the chart of the captures, which no run of a drawing touches. After a click
    /// on a verdict, the place that decided it.
    fn show_capture(&mut self, cx: &mut Context<Self>) {
        self.ask_beside(false, cx);
        let Some((b, at, clicked, chart)) = self.captures.as_ref().and_then(|k| Some((k.bench.as_ref()?, k.picked?, k.clicked, k.chart.clone()))) else { return };
        let f = &b.files[b.rows[at].file];
        let x = std::rc::Rc::new(f.time.clone());
        let curve = |row: usize, ink: &str| {
            let r = &b.rows[row];
            let (x, y) = beside::seen(&x, &r.samples);
            Curve { name: format!("{} {}", f.name, r.channel).into(), unit: scope::unit(&r.unit).map_or("", |u| u.1), ink: c(ink), x, y, run: 0, dashed: false }
        };
        let v = clicked.and_then(|n| b.verdicts.get(n));
        let curves: Vec<Curve> = std::iter::once(curve(at, INKS[0])).chain(v.and_then(|v| second(b, at, v)).map(|o| curve(o, INKS[1]))).collect();
        let places: Vec<f64> = v.map_or_else(Vec::new, |v| v.at.iter().copied().filter(|t| t.is_finite()).collect());
        let (low, high) = places.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, z), t| (a.min(*t), z.max(*t)));
        // Room on both sides of two places, and some hundred samples around one.
        let step = f.time.first().zip(f.time.last()).map_or(0., |(a, z)| (z - a).abs()) / f.time.len().max(2) as f64;
        let around = (3. * (high - low)).max(400. * step);
        let unit = if f.timed { "s" } else { "" };
        if let Some((from, to)) = self.capture_spectrum.filter(|_| f.timed) {
            let r = &b.rows[at];
            // A span chosen on another capture may lie outside this one: then all of this one is taken, and the rows say from when to when.
            let got = voltage::spectrum::of(&f.time, &r.samples, from, to).or_else(|_| voltage::spectrum::of(&f.time, &r.samples, f64::NEG_INFINITY, f64::INFINITY));
            let lines: Vec<Curve> = got.iter().map(|s| Curve { name: format!("{} {}", f.name, r.channel).into(), unit: "dB", ink: c(INKS[0]), x: std::rc::Rc::new(s.hz.clone()), y: std::rc::Rc::new(s.db.clone()), run: 0, dashed: false }).collect();
            self.spectra = vec![(r.channel.clone(), scope::unit(&r.unit).map_or("", |u| u.1), got)];
            chart.update(cx, |c, cx| {
                (c.curves, c.axis, c.axis_unit, c.log) = (lines, "Frequency".into(), "Hz", true);
                c.cursors.clear();
                c.fit(cx);
                cx.notify();
            });
            return cx.notify();
        }
        chart.update(cx, |c, cx| {
            (c.curves, c.axis, c.axis_unit, c.log) = (curves, if unit.is_empty() { "sample" } else { "time" }.into(), unit, false);
            c.cursors.clear();
            c.fit(cx);
            if !places.is_empty() {
                c.look_at(low + (high - low) / 2., around, cx);
                // That marks the middle. The places are what is asked for.
                c.cursors = places;
            }
            cx.notify();
        });
        self.lay_good(clicked.is_none(), cx);
        cx.notify();
    }

    /// Writes the typed channel into `voltage-math.txt` and reads the captures again.
    fn add_math(&mut self, cx: &mut Context<Self>) {
        let Some(k) = &self.captures else { return };
        if k.dirty(cx) || k.boxes_typed(cx) || k.board_typed(cx) {
            return self.say("Save the limits and the boxes first: the captures are read again after a new channel.", false, cx);
        }
        let (folder, at, line) = (k.folder.clone(), k.at.clone(), k.math.read(cx).text().trim().to_string());
        match bench::math::add(&folder, &line) {
            Ok(()) => self.open_captures(&at, cx),
            Err(e) => self.say(format!("Not added. {e}."), false, cx),
        }
    }

    /// Made up: a rail that is switched on, with the power as a channel of math.
    pub fn ask_power_sample(&mut self, cx: &mut Context<Self>) {
        match voltage::captures_sample::put_switch_on(&std::env::temp_dir().join("quarter-voltage-example")) {
            Ok(_) if self.ask_before_leaving(cx, |s, cx| s.ask_power_sample(cx)) => {}
            Ok(f) if self.may_leave(cx) => self.open_captures(&f, cx),
            Ok(_) => {}
            Err(e) => self.say(e, false, cx),
        }
    }

    /// The picked capture in time, or its spectrum over the time that is in sight now.
    fn toggle_capture_spectrum(&mut self, cx: &mut Context<Self>) {
        self.capture_spectrum = match (self.capture_spectrum, &self.captures) {
            (None, Some(k)) => Some(k.chart.read(cx).range()),
            _ => None,
        };
        self.spectra.clear();
        self.show_capture(cx);
    }

    /// Back to the first page. Limits that are not saved ask once.
    pub fn leave_captures(&mut self, cx: &mut Context<Self>) {
        if self.ask_before_leaving(cx, |s, cx| s.leave_captures(cx)) {
            return;
        }
        self.captures = None;
        (self.capture_jobs.reading, self.capture_jobs.looking, self.capture_jobs.checking) = (None, None, None);
        self.home = true;
        self.notice = None;
        cx.notify();
    }

    fn bring_back_limits(&mut self, cx: &mut Context<Self>) {
        let Some(k) = &mut self.captures else { return };
        let was = k.saved.replace("\r\n", "\n");
        let file = k.folder.join(bench::LIMITS);
        let Some(d) = self.drafts.find(&file, &was) else { return };
        // Nobody typed it, and it was kept only because its file was gone. There is a list in the file again, and that one counts.
        if !d.typed() && !k.saved.trim().is_empty() {
            return self.drafts.done(&file);
        }
        k.limits.update(cx, |a, cx| a.set(&d.text, cx));
        // Still gone: a list that comes later goes into the box, as before the crash.
        k.last = (!d.typed()).then(|| d.text.clone());
        k.behind = d.moved_on && d.typed();
        let (told, good) = said(bench::LIMITS, k.behind);
        self.say(told, good, cx);
    }

    /// The same for the boxes. They are filled from setup.txt here, and from the last handover later: neither goes over what comes back.
    fn bring_back_boxes(&mut self, cx: &mut Context<Self>) {
        let Some(k) = &self.captures else { return };
        let file = k.folder.join(bench::SETUP);
        let Some(d) = self.drafts.find(&file, &k.setup_text()) else { return };
        for (name, i, _) in k.lines() {
            if let Some((_, was)) = d.text.lines().filter_map(|l| l.split_once(": ")).find(|l| l.0 == name) {
                i.update(cx, |i, cx| i.set(was, cx));
            }
        }
        // It was saved after all.
        if k.box_work(cx).is_none() {
            return self.drafts.done(&file);
        }
        let (told, good) = said("the boxes under the limits", d.moved_on);
        let (told, good) = match self.notice.take() { Some((first, fine)) => (format!("{first} {told}"), fine && good), None => (told, good) };
        self.say(told, good, cx);
    }

    /// Writes the equipment, the operator, the serial and the company into setup.txt, when a person typed in one of the boxes. None:
    /// they are kept. Else why not.
    pub(crate) fn keep_boxes(&mut self, cx: &mut Context<Self>) -> Option<String> {
        let k = self.captures.as_mut().filter(|k| k.boxes_differ(cx))?;
        let now = k.boxes(cx);
        match bench::keep_lines(&k.folder, &now, &(k.setup.clone(), k.company_was.clone())) {
            Ok(None) => k.setup_kept(now.0),
            Ok(Some(new)) => {
                k.take_setup(new, cx);
                return Some(SETUP_CHANGED.into());
            }
            Err(e) => return Some(format!("{}.", e.trim_end_matches('.'))),
        }
        if let Err(e) = bench::keep_company(&k.folder, &now.1, &k.company_was) {
            return Some(format!("{}.", e.trim_end_matches('.')));
        }
        k.company_was = now.1;
        let file = k.folder.join(bench::SETUP);
        if self.drafts.holds(&file) {
            self.drafts.done(&file);
        }
        None
    }

    /// Save: the limits, and the boxes that setup.txt has a line for. Of the others it says what keeps them.
    pub fn save_limits(&mut self, cx: &mut Context<Self>) {
        let Some(k) = &self.captures else { return };
        let board = k.board(cx) != k.board_was;
        if board && !k.boxes_differ(cx) && !k.limits_differ(cx) && bench::last_limit_open(&k.saved).is_ok() {
            return self.say(HAND_OVER_KEEPS, false, cx);
        }
        self.save_list(cx);
        if board {
            self.say_too(HAND_OVER_KEEPS.into(), cx);
        }
    }

    fn save_list(&mut self, cx: &mut Context<Self>) {
        let Some(k) = &mut self.captures else { return };
        if std::mem::take(&mut k.behind) {
            return self.say(quarter_kit::disk::CHANGED, false, cx);
        }
        // The boxes under the limits too. When only they were typed in, there is no list to write.
        let (typed, listed, setup) = (k.boxes_differ(cx), k.limits_differ(cx), k.folder.join(bench::SETUP));
        let unkept = self.keep_boxes(cx);
        if typed && (!listed || unkept.as_deref() == Some(SETUP_CHANGED)) {
            return match unkept {
                Some(why) => self.say(why, false, cx),
                None => self.say(format!("Saved to {}.", setup.display()), true, cx),
            };
        }
        let Some(k) = &mut self.captures else { return };
        let text = k.limits.read(cx).text().to_string();
        match bench::save_limits(&k.folder, &k.saved, &text) {
            Ok(file) => {
                self.drafts.done(&file);
                // This change is our own: the clock has nothing to read again.
                k.list = Inputs::of([&file]);
                k.saved = bench::read_limits(&k.folder).unwrap_or(text);
                (k.last, k.closed, k.moving, k.again) = (None, None, false, false);
                // It was not checked because its last line had no end. Save has written one.
                let again = k.bad.is_some();
                self.keep_for_next();
                if again {
                    self.judge(cx);
                }
                let said = format!("Limits saved to {}.", file.display());
                match unkept {
                    Some(why) => self.say(format!("{said} {why}"), false, cx),
                    None => self.say(said, true, cx),
                }
            }
            Err(e) => self.say(format!("They were not saved: {e}."), false, cx),
        }
    }

    /// The report. The folder is summed first, away from the window: a report of files that are no more there is not made. It
    /// is summed once more after the person chose the name, right before the file is written.
    pub fn write_captures(&mut self, kind: As, cx: &mut Context<Self>) {
        if self.still_saving(cx) {
            return;
        }
        if self.captures.as_ref().is_some_and(|k| k.bench.is_none()) {
            return self.say(NOT_READ_YET, false, cx);
        }
        if let Some(said) = self.look_at_limits(cx) {
            return self.say(format!("{said} Nothing was written: look at the results, then press it once more."), false, cx);
        }
        let Some((k, b)) = self.captures.as_ref().and_then(|k| Some((k, k.bench.clone()?))) else { return };
        if let Some((n, _)) = k.unread.first() {
            return self.say(format!("Line {n} of the limits cannot be read. Correct or delete it first, so that no limit is missing from the report."), false, cx);
        }
        if k.bad.is_some() {
            return self.say("The limits cannot be read. Correct them first, so that no limit is missing from the report.", false, cx);
        }
        // The three lines and the company are kept beside the captures, as the limits are, so that Git shows them.
        let (boxes, boxes_was) = (k.boxes(cx), (k.setup.clone(), k.company_was.clone()));
        let kept = boxes.clone();
        let (dir, folder, was) = (k.at.clone(), k.folder.clone(), bench::prints(&b));
        // The page of one capture is named after it, and the page of a folder after the folder.
        let name = if k.alone() { k.at.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default() } else { b.folder.clone() };
        let at = dir.clone();
        // The list as it was on the disk when it was judged. It is held against the file once more, as the captures are.
        let (list, place, its) = (k.saved.clone(), k.folder.clone(), k.saved.clone());
        run(self, |s| &mut s.capture_jobs.saving, "Checking that the captures are the same", cx, move |signal: &Signal| -> Result<Step<(Report, String, Prints)>, String> {
            if let Some(new) = changed(&at, &was, signal)? {
                return Ok(Step::Moved(new));
            }
            if !list_is(&folder, &list) {
                return Err(format!("{LIST_CHANGED} while the captures were checked, so nothing was written. Press it once more"));
            }
            let report = bench_out::report_with(&b, &boxes.1, &boxes.0);
            if !signal.may_write() {
                return Err(STOPPED.into());
            }
            if let Some(now) = bench::keep_lines(&folder, &boxes, &boxes_was)? {
                return Ok(Step::Setup(now));
            }
            Ok(Step::Good((report, name, was)))
        }, move |s, out, cx| {
            let Some((report, name, was)) = s.unmoved(&dir, out, cx) else { return };
            if let Some(k) = s.captures.as_mut().filter(|k| k.at == dir) {
                k.setup_kept(kept.0);
                // The report has it already, so a name that cannot be written does not stop it. Leaving the page asks about it.
                if bench::keep_company(&k.folder, &kept.1, &k.company_was).is_ok() {
                    k.company_was = kept.1;
                }
            }
            let at = dir.clone();
            let still = move |signal: &Signal| -> Result<(), String> {
                if !list_is(&place, &its) {
                    return Err("the limits were changed by another program before the file was written. Look at the results, then save the report again".into());
                }
                if bench::prints_on_disk(&at, signal.flag(), &|n, of| signal.far(n, of))? == was {
                    return Ok(());
                }
                Err("the captures in this folder changed before the file was written. Look at the results, then save the report again".into())
            };
            keep_if(report, kind, dir.parent().unwrap_or(&dir), &name, |s| &mut s.capture_jobs.saving, cx, still, |s, text, good, cx| {
                s.say(text, good, cx);
                if !good {
                    s.look_at_captures(cx);
                }
            });
        });
    }

    /// Hands every limit of this board, as Voltage held it, to Entropy: `measured.quarter.txt` beside the captures. Entropy
    /// pools several boards into the worst one, the spread and the yield, and never decides a pass again.
    pub fn hand_over_captures(&mut self, cx: &mut Context<Self>) {
        if self.still_saving(cx) {
            return;
        }
        if self.captures.as_ref().is_some_and(|k| k.bench.is_none()) {
            return self.say(NOT_READ_YET, false, cx);
        }
        if let Some(said) = self.look_at_limits(cx) {
            return self.say(format!("{said} Nothing was handed over: look at the results, then press it once more."), false, cx);
        }
        let Some((k, b)) = self.captures.as_ref().and_then(|k| Some((k, k.bench.clone()?))) else { return };
        if k.alone() {
            return self.say("One capture is open, and a handover is of a whole board. Click Check its folder first.", false, cx);
        }
        if k.dirty(cx) {
            return self.say("Save the limits first: Entropy checks the limits.txt that the handover names.", false, cx);
        }
        if k.bad.is_some() {
            return self.say("The limits cannot be read, so nothing was handed over. Correct and save them first.", false, cx);
        }
        let (judged, id) = (k.limits.read(cx).text().to_string(), unit_id(k, cx));
        // The three lines are kept as with a report: setup.txt always has the serial that was used last.
        let (boxes, boxes_was) = (k.boxes(cx), (k.setup.clone(), k.company_was.clone()));
        let (kept, board) = (boxes.0.clone(), k.board(cx));
        let (dir, was) = (k.folder.clone(), bench::prints(&b));
        let at = dir.clone();
        run(self, |s| &mut s.capture_jobs.saving, "Handing over", cx, move |signal: &Signal| -> Result<Step<(String, String)>, String> {
            if let Some(new) = changed(&at, &was, signal)? {
                return Ok(Step::Moved(new));
            }
            // This sums every file once more, and refuses one that is not as it was measured.
            let h = bench_out::handover(&b, &at, &id)?;
            // It sums the limits.txt that is on the disk now: that has to be the one that was judged here.
            if !bench::read_limits(&at).is_ok_and(|now| bench::is_saved(&judged, &now)) {
                return Err("limits.txt changed since it was opened here, so nothing was handed over. Open the folder again".into());
            }
            if !signal.may_write() {
                return Err(STOPPED.into());
            }
            if let Some(now) = bench::keep_lines(&at, &boxes, &boxes_was)? {
                return Ok(Step::Setup(now));
            }
            let (file, wrote) = match bench_out::write_handover(&h, &at) {
                Ok(done) => done,
                Err(e) => return Ok(Step::Half(boxes.0, e)),
            };
            // Entropy opens the folder of the boards next, without asking where.
            if let (Some(cards), Some(parent)) = (quarter_link::cards_dir(), at.parent()) {
                quarter_link::handover::remember_boards(&cards, parent);
            }
            Ok(Step::Good((format!("Handed over to Entropy{}: {}", if wrote { "" } else { ", unchanged" }, file.display()), handed_words(&h, ""))))
        }, move |s, out, cx| {
            let Some((said, handed)) = s.unmoved(&dir, out, cx) else { return };
            if let Some(k) = s.captures.as_mut().filter(|k| k.at == dir) {
                k.handed = Some(handed);
                k.setup_kept(kept);
                k.board_was = board;
            }
            s.say(said, true, cx);
        });
    }

    /// From one capture to the folder that it lies in.
    fn check_its_folder(&mut self, cx: &mut Context<Self>) {
        let Some(folder) = self.captures.as_ref().map(|k| k.folder.clone()) else { return };
        if !self.ask_before_leaving(cx, |s, cx| s.check_its_folder(cx)) && self.may_leave(cx) {
            self.open_captures(&folder, cx);
        }
    }

    /// The board after this one, beside it in the parent folder: one folder per board, in the order of their names.
    pub fn next_board(&mut self, cx: &mut Context<Self>) {
        let Some(folder) = self.captures.as_ref().map(|k| k.folder.clone()) else { return };
        match next_board(&folder) {
            Some(_) if self.ask_before_leaving(cx, |s, cx| s.next_board(cx)) => {}
            Some(f) if self.may_leave(cx) => self.open_captures(&f, cx),
            Some(_) => {}
            None => {
                let parent = folder.parent().map(|p| p.display().to_string()).unwrap_or_default();
                self.say(format!("This is the last board in {parent}. In Entropy, pick that folder: it holds one folder per board."), true, cx);
            }
        }
    }

    /// `window` is how wide the window is. The result has to be seen at any size: a column that there is no room for
    /// stands in the second line of its row.
    pub fn captures_page(&self, k: &Captures, window: f32, cx: &Context<Self>) -> Div {
        let t = &self.theme;
        let dirty = k.limits_differ(cx) || k.boxes_differ(cx);
        // Save ends the last line then, which is all that is missing.
        let open_end = k.closed.is_none() && bench::last_limit_open(&k.saved).is_err();
        let field = |i: Entity<Input>| div().flex().flex_1().items_center().h(px(quarter_kit::scale::FORM_ROW)).px_2().rounded_md().bg(c(t.surface_hover)).child(div().flex_1().min_w_0().child(i));
        let left = quarter_kit::dock::region(t).flex().flex_col().flex_none().w(px(400.)).min_h_0()
            .child(div().flex().flex_none().items_center().h(px(40.)).px_3().child(div().flex_1().child(small_title(t, "Limits, one per line"))).child(button(t, "save-limits", if dirty || open_end { "Save" } else { "Saved" }, None, quarter_kit::Kind::Quiet, cx.listener(|s, _, _, cx| s.save_limits(cx)))))
            .child(div().id("limits").debug_selector(|| "limits-box".into()).flex_1().min_h(px(BOX)).mx_3().p_2().rounded(px(12.)).bg(c(quarter_kit::tokens::colour(t, "fill"))).overflow_scroll().track_scroll(&k.rolled).child(k.limits.clone()))
            .children(self.before(k, cx).map(|name| div().flex().flex_none().px_3().pt_2().child(button(t, "use-limits", format!("Use the limits from {name}"), None, Kind::Quiet, cx.listener(|s, _, _, cx| s.use_limits_before(cx))).debug_selector(|| "use-limits".into()))))
            .children(k.message().map(|e| div().id("bad-limits").debug_selector(|| "bad-limits".into()).flex_none().max_h(px(MESSAGE)).overflow_y_scroll().follows_focus().mx_2().mt_2().p_2().rounded_md().bg(c(t.removed_bg)).text_color(c(t.removed_ink)).text_size(px(quarter_kit::scale::LABEL)).child(e)));
        // What is below gives way to the box of the limits, and is scrolled when the window is low.
        let below = div().id("limits-below").flex().flex_col().min_h_0().overflow_y_scroll().follows_focus()
            .child(div().flex().flex_col().flex_none().gap_2().p_3()
                .child(div().flex().items_center().h(px(32.)).px(px(10.)).rounded(px(10.)).bg(c(quarter_kit::tokens::colour(t, "fill"))).child(div().flex_1().min_w_0().child(k.company.clone())))
                .child(div().flex().items_center().child(field(k.equipment.clone())))
                .child(div().flex().items_center().child(field(k.operator.clone())))
                .child(div().flex().gap_2().child(button(t, "report", "Save report…", Some("file-text"), Kind::Primary, cx.listener(|s, _, _, cx| s.write_captures(As::Page, cx)))).child(button(t, "excel", "Export to Excel…", None, Kind::Quiet, cx.listener(|s, _, _, cx| s.write_captures(As::Excel, cx))))))
            .child(div().flex_none().px_3().py_2().text_size(px(quarter_kit::scale::LABEL)).text_color(c(t.ink_3)).child("Channel, measurement, then >=, <= or a range, with the unit. Example: CH1 max <= 3.6 V. To limit a line to some files, start it with the file name and a colon. * is a wildcard. Measurements: max, min, peak to peak, mean, RMS, high level, low level, frequency, period, duty cycle, rise time, fall time, positive width, negative width, overshoot, undershoot. Add worst cycle, mean or std dev for all cycles, such as CLK period std dev <= 50 ps. For a phase: phase from CH1 to CH2 85..95 deg. For a mask file beside the captures: CLK mask eye.mask >= 1000 cycles. To hold a limit in a part of the time, end it with from 20 us to 5 ms. Optional lines: accuracy 1.5 % + 10 mV for the scope and probe, CH1 unit V if the file gives no unit, Time unit s if it gives none for the time, CH4 probe 100 mV per A for a current probe, and rule simple."))
            // To Entropy: one board of several, by its serial.
            .child(div().flex().flex_col().flex_none().gap_2().p_3()
                .child(small_title(t, "Hand over to Entropy"))
                .child(div().flex().items_center().gap_2().child(field(k.serial.clone())).child(field(k.revision.clone())))
                .child(div().flex().items_center().child(field(k.product.clone())))
                // The condition has the whole width, so its hint is never cut; the buttons have a row of their own.
                .child(div().flex().items_center().child(field(k.condition.clone())))
                .child(div().flex().items_center().gap_2()
                    .child(button(t, "hand-over", "Hand over", Some("external-link"), Kind::Quiet, cx.listener(|s, _, _, cx| s.hand_over_captures(cx))))
                    .child(button(t, "next-board", "Next board", Some("chevron-right"), Kind::Quiet, cx.listener(|s, _, _, cx| s.next_board(cx)))))
                .child(div().text_size(px(quarter_kit::scale::LABEL)).text_color(c(t.ink_3)).child(k.handed.clone().unwrap_or_else(|| "One folder for each board, with its own serial. In Entropy, pick the parent folder, one folder per board: it pools them into the worst one, the spread and the yield. Not checked stays not checked.".into()))));
        let left = left.child(below)
            .children(self.capture_jobs.saving.as_ref().and_then(|j| j.line(t, "voltage", "stop-saving", cx, cx.listener(|s, _, _, cx| s.stop_saving(cx)))).map(|l| l.px_3().pb_3()));
        let Some(b) = &k.bench else {
            return quarter_kit::dock::split(&t).flex_1().min_w_0().min_h_0().child(left).child(quarter_kit::dock::region(t).flex_1().child(message(t, "voltage", "Reading the captures", &[], self.capture_jobs.reading.as_ref().and_then(|j| j.line(t, "voltage", "stop-reading", cx, cx.listener(|s, _, _, cx| s.stop_reading(cx)))).map(|l| l.into_any_element()))));
        };
        let cell = |w: f32| div().flex_none().w(px(w)).pr_3().truncate();
        // The selector is a no-op outside tests: a window test finds the row by it and clicks it.
        let line = |id: SharedString, on: bool| div().debug_selector({ let name = id.to_string(); move || name }).id(id).role(Role::ListItem).aria_selected(on).flex().flex_none().items_center().min_h(px(32.)).px_3().mx_2().rounded(px(10.)).cursor_pointer().when(on, |d| d.bg(c(t.surface_selected))).when(!on, |d| d.hover(|h| h.bg(c(t.surface_hover))));
        let head = |names: &[(&'static str, f32)]| div().flex().flex_none().items_center().h(px(30.)).px_3().mx_2().mb_1().rounded(px(8.)).bg(c(quarter_kit::tokens::colour(t, "fill"))).children(names.iter().map(|(n, w)| if *w > 0. { cell(*w).child(small_title(t, *n)) } else { div().flex_1().min_w_0().child(small_title(t, *n)) }));
        // One channel with its numbers and no answer.
        let plain = |i: usize, cx: &Context<Self>| {
            let r = &b.rows[i];
            let facts = bench_out::facts(b, i).into_iter().take(5).map(|(n, v)| format!("{} {v}", n.to_lowercase())).collect::<Vec<_>>().join(",  ");
            line(format!("row {i}").into(), k.picked == Some(i)).child(cell(260.).child(both_ends(&b.files[r.file].name))).child(cell(110.).child(r.channel.clone())).child(div().flex_1().min_w_0().truncate().text_color(c(t.ink_2)).child(if r.why.is_empty() { facts } else { r.why.clone() }))
                .on_click(cx.listener(move |s, _, _, cx| s.pick_row(i, cx))).into_any_element()
        };
        let mut rows = vec![];
        let total;
        if let Some(o) = &k.odd {
            total = o.lines.len();
            let chips = |all: Vec<AnyElement>| div().flex().flex_none().flex_wrap().gap_2().px_4().pb_2().children(all).into_any_element();
            let one = |id: String, words: String, on: bool, channel: String, what: What| {
                let name = id.clone();
                quarter_kit::pieces::chip(t, SharedString::from(id), words, on).debug_selector(move || name).on_click(cx.listener(move |s, _, _, cx| s.pick_odd(&channel, what, cx))).into_any_element()
            };
            rows.push(chips(odd::channels(b).into_iter().map(|of| one(format!("odd-channel {of}"), of.clone(), of.trim() == o.channel, of, o.what)).collect()));
            rows.push(chips(What::ALL.into_iter().map(|w| one(format!("odd-what {}", w.key()), w.name().to_string(), w == o.what, o.channel.clone(), w)).collect()));
            rows.push(div().debug_selector(|| "odd-says".into()).flex_none().px_4().pb_2().child(o.says()).into_any_element());
            if !odd::of_many(o.what).is_empty() {
                rows.push(div().flex_none().px_4().pb_2().text_size(px(quarter_kit::scale::LABEL)).text_color(c(t.ink_2)).child(odd::of_many(o.what)).into_any_element());
            }
            rows.push(div().flex().flex_none().px_4().pb_2().child(button(t, "odd-limit", format!("Start a limit: {}", o.title()), None, Kind::Quiet, cx.listener(|s, _, w, cx| s.start_limit(w, cx))).debug_selector(|| "odd-limit".into())).into_any_element());
            rows.push(head(&[("Capture", 200.), ("Value", 110.), ("From the middle value", 0.)]).into_any_element());
            for (i, l) in o.lines.iter().enumerate().take(MOST) {
                let row = l.row;
                let (value, from) = match &l.value { Ok(v) => (quarter_report::text(*v, &o.unit), o.distance(l)), Err(_) => (String::new(), "no value to compare".to_string()) };
                let below = l.value.as_ref().err().cloned().unwrap_or_else(|| o.why(l));
                let said = SharedString::from([l.name.as_str(), value.as_str(), from.as_str(), below.as_str()].into_iter().filter(|w| !w.is_empty()).collect::<Vec<_>>().join(", "));
                rows.push(line(format!("odd {i}").into(), row.is_some() && k.picked == row).aria_label(said).flex_col().items_start().justify_center().py_1()
                    .child(div().flex().items_center().w_full().min_h(px(24.)).child(cell(200.).child(both_ends(&l.name))).child(cell(110.).font_family(t.font_mono).child(value)).child(div().flex_1().min_w_0().truncate().when(l.different, |d| d.font_weight(FontWeight::SEMIBOLD)).child(from)))
                    .when(!below.is_empty(), |d| d.child(div().w_full().pb_1().text_size(px(quarter_kit::scale::LABEL)).text_color(c(t.ink_2)).child(below)))
                    .on_click(cx.listener(move |s, _, _, cx| match row { Some(i) => s.pick_row(i, cx), None => s.say(NO_CURVE, false, cx) })).into_any_element());
            }
        } else if b.limits.all.is_empty() {
            rows.push(head(&[("File", 260.), ("Channel", 110.), ("Measurements", 0.)]).into_any_element());
            total = b.rows.len();
            for i in 0..b.rows.len().min(MOST) {
                rows.push(plain(i, cx));
            }
        } else {
            let [limit_in, margin_in, file_in] = columns_beside(window);
            let columns = [("File", 200., file_in), ("Channel", 80., true), ("Measurement", 110., true), ("Value", 125., true), ("Limit", 140., limit_in), ("Margin", 150., margin_in), ("Result", 0., true)];
            rows.push(head(&columns.into_iter().filter(|c| c.2).map(|c| (c.0, c.1)).collect::<Vec<_>>()).into_any_element());
            total = b.verdicts.len();
            for (i, (n, row, v)) in sorted(b).into_iter().enumerate().take(MOST) {
                let (file, channel) = (v.place[0].clone(), v.place[1].clone());
                let (ink, sign) = match v.answer { Answer::Held => (t.added_ink, "check"), Answer::Crossed => (t.removed_ink, "x"), Answer::NotChecked(_) => (t.changed_ink, "alert") };
                // What stands behind the value, and the reason, have the whole width below.
                let (value, behind) = v.found.split_once(", ").unwrap_or((&v.found, ""));
                let (range, margin) = (v.range(), v.margin_text());
                let moved = |here: bool, word: &str, text: &str| if here || text.is_empty() { String::new() } else { format!("{word} {text}.") };
                let below = [if file_in || file.is_empty() { String::new() } else { format!("{file}.") }, moved(limit_in, "Limit", &range), moved(margin_in, "Margin", &margin), if behind.is_empty() { String::new() } else { format!("{}{}.", behind[..1].to_uppercase(), &behind[1..]) }, v.answer.why().to_string(), bench_out::look_at(b, &b.verdicts[n]).unwrap_or_default()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" ");
                // What a screen reader says of the row, and what a window test reads of it.
                let said = SharedString::from(format!("{}, {}, {}: {}", if file.is_empty() { "all files" } else { &file }, channel, v.what, v.answer.word()));
                rows.push(line(format!("verdict {i}").into(), (row.is_some() && k.picked == row) || k.clicked == Some(n)).aria_label(said).flex_col().items_start().justify_center().py_1()
                    .child(div().flex().items_center().w_full().min_h(px(24.))
                        .when(file_in, |d| d.child(cell(200.).child(if file.is_empty() { "all files".into() } else { both_ends(&file) }))).child(cell(80.).child(channel)).child(cell(110.).child(v.what.clone())).child(cell(125.).font_family(t.font_mono).child(value.to_string())).when(limit_in, |d| d.child(cell(140.).text_color(c(t.ink_2)).child(range))).when(margin_in, |d| d.child(cell(150.).font_family(t.font_mono).text_color(c(t.ink_2)).child(margin)))
                        .child(div().flex().flex_1().min_w_0().items_center().gap_2().child(icon(sign, 15., c(ink))).child(div().debug_selector(move || format!("result {i}")).flex_none().font_weight(FontWeight::SEMIBOLD).text_color(c(ink)).child(v.answer.word()))))
                    .when(!below.is_empty(), |d| d.child(div().w_full().pb_1().text_size(px(quarter_kit::scale::LABEL)).text_color(c(t.ink_2)).child(below)))
                    .on_click(cx.listener(move |s, _, _, cx| s.pick_verdict(n, cx))).into_any_element());
            }
        }
        // Of one capture every channel has a line, also one that no limit names: its curve is opened there.
        if k.alone() && !b.limits.all.is_empty() {
            let free: Vec<usize> = (0..b.rows.len()).filter(|i| !b.verdicts.iter().any(|v| v.row == Some(*i) || v.other == Some(*i))).collect();
            if !free.is_empty() {
                rows.push(head(&[("No limit", 260.), ("Channel", 110.), ("Measurements", 0.)]).mt_2().into_any_element());
                rows.extend(free.into_iter().take(MOST).map(|i| plain(i, cx)));
            }
        }
        if total > MOST {
            rows.push(div().px_4().py_2().text_color(c(t.ink_2)).child(format!("{} more not shown here. The report and the Excel file list all of them.", total - MOST)).into_any_element());
        }
        let notes: Vec<String> = b.files.iter().filter_map(|f| f.refused.as_ref().map(|e| format!("{} was not read: {e}.", f.name))).chain(b.files.iter().flat_map(|f| f.notes.iter().map(move |n| format!("{}: {n}", f.name)))).chain((!b.others.is_empty()).then(|| format!("Not read, because they are not CSV or TSV files: {}.", b.others.join(", ")))).chain(bench_out::list_not_read(b)).chain((!b.unnamed().is_empty()).then(|| format!("{} may be a capture: it is not named .csv or .tsv, so it was not read. Rename it to end in .csv.", b.unnamed().join(", ")))).collect();
        let worst = if k.bad.is_some() { (t.changed_ink, "alert") } else if b.limits.all.is_empty() { (t.ink, "") } else if b.crossed() > 0 { (t.removed_ink, "x") } else if b.not_all() { (t.changed_ink, "alert") } else { (t.added_ink, "check") };
        let (first, more) = bench_out::line(b, k.bad.is_some());
        let more = if k.doubtful.is_some() && !b.verdicts.is_empty() { format!("Results as of the last complete limits. {more}") } else { more };
        let clicked = k.clicked.and_then(|n| b.verdicts.get(n));
        let right = quarter_kit::dock::split(&t).flex_col().flex_1().min_w_0().min_h_0()
            // With a good one the panel below is higher. In a low window it gives way, so that a different capture can be clicked:
            // the heading and two rows stay.
            .child(quarter_kit::dock::region(t).flex().flex_col().flex_1().min_h_0().when(self.beside.on(), |d| d.min_h(px(164.)))
                .child(div().flex().flex_none().items_center().gap_2().px_4().min_h(px(48.)).py_2().when(!worst.1.is_empty(), |d| d.child(icon(worst.1, 18., c(worst.0)))).child(div().flex_1().min_w_0().child(div().text_size(px(quarter_kit::scale::TITLE)).font_weight(FontWeight::SEMIBOLD).text_color(c(worst.0)).child(first)).child(div().text_size(px(quarter_kit::scale::LABEL)).text_color(c(t.ink_3)).child(more)))
                    .when(k.odd.is_some() || b.files.len() > 1 && !b.rows.is_empty(), |d| d.child(button(t, "odd-one", if k.odd.is_some() { "Back to the results" } else { "Which one is different?" }, None, Kind::Quiet, cx.listener(|s, _, _, cx| s.turn_odd(cx))).debug_selector(|| "odd-one".into())))
                    .when(k.alone(), |d| d.child(button(t, "its-folder", "Check its folder", Some("folder-open"), Kind::Quiet, cx.listener(|s, _, _, cx| s.check_its_folder(cx))).debug_selector(|| "its-folder".into()))))
                .child(div().id("verdicts").flex().flex_col().flex_1().min_h_0().overflow_y_scroll().follows_focus().children(rows).children(notes.into_iter().map(|n| div().px_4().pt_2().text_size(px(quarter_kit::scale::LABEL)).text_color(c(t.changed_ink)).child(n)))))
            .children(k.lost.as_ref().map(|e| div().id("lost").flex_none().p_3().rounded_md().bg(c(t.removed_bg)).text_color(c(t.removed_ink)).text_size(px(quarter_kit::scale::LABEL)).child(format!("No curve is shown: the captures could not be read again: {e}. The results above are from the last time they were read."))))
            .children(k.picked.filter(|_| k.lost.is_none()).map(|i| quarter_kit::dock::region(t).flex().flex_col().debug_selector(|| "curve-panel".into()).flex_none().h(px(self.beside.panel())).when(self.beside.on(), |d| d.flex_shrink(1.).min_h_0())
                .child(div().flex().flex_none().flex_wrap().items_center().gap_x_2().min_h(px(34.)).px_4().child(div().flex_none().font_weight(FontWeight::SEMIBOLD).child(format!("{}, {}", b.files[b.rows[i].file].name, b.rows[i].channel))).when(b.rows[i].unit.is_empty(), |d| d.child(div().text_color(c(t.ink_3)).child("no unit in the file")))
                    .children(self.good_button(b, i, cx))
                    .when(b.files[b.rows[i].file].timed, |d| d.child(button(t, "capture-spectrum", if self.capture_spectrum.is_some() { "Back to time" } else { "Spectrum" }, None, Kind::Quiet, cx.listener(|s, _, _, cx| s.toggle_capture_spectrum(cx))).debug_selector(|| "capture-spectrum".into())))
                    // The second signal in the colour of its curve, and where the answer was read.
                    .children(clicked.and_then(|v| second(b, i, v)).map(|o| div().flex_none().font_weight(FontWeight::SEMIBOLD).text_color(c(INKS[1])).child(format!("and {}", b.rows[o].channel))))
                    .children(clicked.map(|v| div().debug_selector(|| "place".into()).flex_1().min_w(px(240.)).truncate().text_size(px(quarter_kit::scale::LABEL)).text_color(c(t.ink_2)).child(bench_out::place_says(b, v))))
                    // The curve is the one that was read, until the file is seen to be the same.
                    .children(self.capture_jobs.checking.as_ref().and_then(Job::words).map(|w| div().flex_none().text_size(px(quarter_kit::scale::LABEL)).text_color(c(t.changed_ink)).child(w))))
                .children(self.beside_bar(b, i, window, cx))
                .children(self.beside_words(b, i, cx))
                // Kept from one draw of the page to the next until the chart itself says that it changed: a dense curve is thousands of
                // strokes, GPUI lays them out again each time they are painted, and each step of a job and each button under the pointer draws the page.
                // A mouse click on a button still paints it: GPUI then draws every view again, kept or not.
                .child(div().debug_selector(|| "curve".into()).flex_1().min_h_0().when(self.beside.on(), |d| d.min_h(px(96.))).px_2().child(k.chart.clone().cached(gpui::StyleRefinement::default().size_full())))
                // The numbers under the curve scroll when there is no room for all of them. They give way before the words over it.
                .child(div().id("curve-facts").flex().flex_none().when(self.beside.on(), |d| d.flex_shrink(1000.).min_h_0()).overflow_y_scroll().follows_focus().flex_wrap().gap_x_5().gap_y_1().px_4().py_2()
                    .children(self.spectra.iter().filter(|_| self.capture_spectrum.is_some()).flat_map(|(_, unit, got)| match got { Ok(s) => s.rows(unit), Err(why) => vec![("Spectrum".to_string(), format!("Not checked: {why}"))] }).map(|(n, v)| div().child(div().text_size(px(quarter_kit::scale::NOTE)).text_color(c(t.ink_3)).child(n)).child(div().font_weight(FontWeight::MEDIUM).text_size(px(quarter_kit::scale::LABEL)).child(v))))
                    .children(bench_out::facts(b, i).into_iter().map(|(n, v)| div().child(div().text_size(px(quarter_kit::scale::NOTE)).text_color(c(t.ink_3)).child(n)).child(div().font_weight(FontWeight::MEDIUM).text_size(px(quarter_kit::scale::LABEL)).child(v))))
                    .child(div().flex().items_center().gap_2().child(div().w(px(240.)).h(px(30.)).px_2().flex().items_center().rounded_md().bg(c(t.surface_hover)).child(k.math.clone())).child(button(t, "add-math", "Add channel", None, Kind::Quiet, cx.listener(|s, _, _, cx| s.add_math(cx))))))));
        quarter_kit::dock::split(&t).flex_1().min_h_0().min_w_0().child(left).child(right)
    }
}

/// Whether limits.txt still says what was judged.
fn list_is(folder: &Path, was: &str) -> bool {
    bench::read_limits(folder).is_ok_and(|now| bench::same_limits(&now, was))
}

/// The row of the second curve of a verdict, when the first one is this row. Both are in one file, which has one time.
fn second(b: &Bench, row: usize, v: &bench::Verdict) -> Option<usize> {
    v.other.filter(|o| *o != row && b.rows[*o].file == b.rows[row].file)
}

/// The lines between which the cursor is after a change, counted from 0. Two when the same line stands there twice.
fn typed_lines(was: &str, now: &str) -> (usize, usize) {
    let (a, b) = (was.as_bytes(), now.as_bytes());
    let front = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let back = a.iter().rev().zip(b.iter().rev()).take_while(|(x, y)| x == y).count();
    let line = |end: usize| b[..end].iter().filter(|x| **x == b'\n').count();
    let (one, two) = (line((front + b.len().saturating_sub(a.len())).min(b.len())), line(b.len() - back));
    (one.min(two), one.max(two))
}

/// Whether the limit, the margin and the file have a column of their own in a window this wide. The channel, what was
/// measured, its value and the result are always in the row. What is left of the window after the rail, the panel of
/// limits and the gaps is the table's.
fn columns_beside(window: f32) -> [bool; 3] {
    let room = window - 500.;
    let mut used = 80. + 110. + 125. + 130.;
    [140., 150., 200.].map(|wide| {
        used += wide;
        used <= room
    })
}

/// The sample's five boards where they were written before, while all five are still there.
pub fn sample_there(cards: &Path) -> Option<PathBuf> {
    let f = quarter_link::handover::last_boards(cards)?;
    let all = voltage::boards_sample::BOARDS.iter().all(|(name, ..)| f.join(name).is_dir());
    (f.file_name().is_some_and(|n| n == voltage::boards_sample::FOLDER) && all).then_some(f)
}

/// The next folder of captures beside `folder`, by name: the next board. None for the last.
pub fn next_board(folder: &Path) -> Option<PathBuf> {
    let parent = folder.parent()?;
    let me = folder.file_name()?.to_os_string();
    let mut boards: Vec<PathBuf> = std::fs::read_dir(parent).ok()?.flatten().map(|e| e.path()).filter(|p| p.is_dir() && Volt::is_captures(p)).collect();
    boards.sort();
    boards.into_iter().find(|p| p.file_name().is_some_and(|n| n.to_os_string() > me))
}

/// Who the board is, from the boxes of the page. An empty box says nothing: the folder names the unit.
fn unit_id(k: &Captures, cx: &gpui::App) -> bench_out::UnitId {
    let word = |i: &Entity<Input>| Some(i.read(cx).text().trim().to_string()).filter(|w| !w.is_empty());
    bench_out::UnitId { name: None, product: word(&k.product), serial: word(&k.serial), revision: word(&k.revision), condition: word(&k.condition) }
}

/// The same of a handover that was read again: when it is an old one, with the first reason for that.
fn handed_as_read(r: &quarter_link::handover::Read) -> String {
    if r.state == quarter_link::handover::State::Fresh {
        return handed_words(&r.handover, "");
    }
    let reasons = r.reasons();
    let why = reasons.first().map_or("The folder changed since", |w| w.trim_end_matches('.'));
    handed_words(&r.handover, &format!(" {why}: hand over again."))
}

/// What a handover beside captures holds, in words. `old`: why it does not count any more, empty when every file is as it was then.
fn handed_words(h: &quarter_link::handover::Handover, old: &str) -> String {
    let unit = h.serial.clone().or(h.unit_name.clone()).unwrap_or_default();
    let under = [h.revision.as_ref().map(|r| format!("revision {r}")), h.condition.clone()].into_iter().flatten().collect::<Vec<_>>().join(", ");
    let under = if under.is_empty() { String::new() } else { format!(" ({under})") };
    format!("Handed over as {unit}{under}: {} rows, {} not checked.{old}", h.rows.len(), h.not_checked())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the handover beside these captures holds now, as the page reads it when the folder is opened.
    fn handed_before(folder: &Path) -> Option<String> {
        let r = quarter_link::handover::read(&quarter_link::handover::place(folder, "measured")).ok()?;
        Some(handed_as_read(&r))
    }

    /// Gate blocker 6: the capture's curve was drawn in the chart that a run of the drawing behind the page repaints. The
    /// captures have a chart of their own, and no line of this file reaches the other one.
    #[test]
    fn the_captures_page_draws_in_a_chart_of_its_own() {
        let code = include_str!("captures.rs").split("#[cfg(test)]").next().unwrap();
        assert!(!code.contains("self.chart") && !code.contains("s.chart"), "the drawing's chart is used on the captures page");
        assert!(code.contains("k.chart.clone()") && code.contains("chart: Entity<Chart>"));
    }

    /// The sample's boards open where they were written before, and only while all five are there.
    #[test]
    fn the_sample_opens_where_it_was_written() {
        let d = std::env::temp_dir().join(format!("voltage-ui-sample-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let cards = d.join("Quarter/apps");
        let five = voltage::boards_sample::put(&d).unwrap();
        assert_eq!(sample_there(&cards), None, "never written: ask where");
        quarter_link::handover::remember_boards(&cards, &five);
        assert_eq!(sample_there(&cards), Some(five.clone()));
        // An old board folder remembered is not the sample.
        quarter_link::handover::remember_boards(&cards, &five.join("board-05"));
        assert_eq!(sample_there(&cards), None);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Next board goes to the next folder of captures by name, and there is none after the last.
    #[test]
    fn next_board_is_the_next_folder_of_captures() {
        let d = std::env::temp_dir().join(format!("voltage-ui-next-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        for b in ["board-01", "board-02", "board-03"] {
            std::fs::create_dir_all(d.join(b)).unwrap();
            std::fs::write(d.join(b).join("rail.csv"), "t,v\n0,1\n").unwrap();
        }
        std::fs::create_dir_all(d.join("notes")).unwrap();
        assert_eq!(next_board(&d.join("board-01")), Some(d.join("board-02")));
        assert_eq!(next_board(&d.join("board-03")), None, "notes has no captures");
        let _ = std::fs::remove_dir_all(&d);
    }

    /// A board's captures, checked and handed over as the window does it: the page then says what Entropy has.
    #[test]
    fn a_board_handed_over_says_what_entropy_has() {
        let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../voltage/tests/data/units/board-01");
        let dir = std::env::temp_dir().join(format!("voltage-ui-hand-{}", std::process::id())).join("board-01");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for f in ["limits.txt", "rail.csv"] {
            std::fs::copy(from.join(f), dir.join(f)).unwrap();
        }
        assert_eq!(handed_before(&dir), None, "nothing handed over yet");
        let mut b = bench::read(&dir).unwrap();
        let (l, unread) = bench::limits_so_far(&bench::read_limits(&dir).unwrap()).unwrap();
        assert!(unread.is_empty());
        b.hold(l);
        let id = bench_out::UnitId { product: None, serial: Some("SN-0001".into()), revision: Some("B".into()), condition: Some("25 C, 5.0 V in".into()), ..Default::default() };
        bench_out::hand_over(&b, &dir, &id).unwrap();
        let said = handed_before(&dir).unwrap();
        assert!(said.starts_with("Handed over as SN-0001 (revision B, 25 C, 5.0 V in): ") && said.contains("not checked"), "{said}");
        let h = quarter_link::handover::read(&quarter_link::handover::place(&dir, "measured")).unwrap().handover;
        assert_eq!((h.revision.as_deref(), h.condition.as_deref()), (Some("B"), Some("25 C, 5.0 V in")), "carried in the handover");
        std::fs::write(dir.join("rail.csv"), "changed").unwrap();
        assert!(handed_before(&dir).unwrap().contains("hand over again"), "a changed capture makes it old");
        // A report that was saved into the folder is named: neither the captures nor the limits changed.
        std::fs::copy(from.join("rail.csv"), dir.join("rail.csv")).unwrap();
        assert_eq!(handed_before(&dir), Some(said), "as it was");
        std::fs::write(dir.join("report.html"), "<p>").unwrap();
        let old = handed_before(&dir).unwrap();
        assert!(old.ends_with(" report.html came after the handover and was not measured: hand over again."), "{old}");
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }
}

/// The captures page in a real window of GPUI's test platform. These tests open it the way a person does and read what the
/// window holds and what it draws. What each of them calls on the window's own methods instead of a person's hands is
/// said in its comment.
#[cfg(test)]
mod window_tests {
    use super::*;

    /// Two captures and the limits of board-01, with a limit on CH2 added. `clock.csv` has CH1 (a flat 5 V, so the mean
    /// of 3.2..3.4 V fails) and CH2 (up to 3.3 V); `rail.csv` is board-01's own, with CH1 only, so the CH2 limit cannot be
    /// held there. The rows of the page, in file order, are: clock CH1, clock CH2, rail CH1.
    fn folder(tag: &str) -> PathBuf {
        let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../voltage/tests/data/units/board-01");
        let dir = std::env::temp_dir().join(format!("voltage-ui-window-{}-{tag}", std::process::id())).join("board-01");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::copy(from.join("rail.csv"), dir.join("rail.csv")).unwrap();
        let limits = std::fs::read_to_string(from.join("limits.txt")).unwrap();
        std::fs::write(dir.join("limits.txt"), format!("{limits}CH2 max <= 3.6 V\n")).unwrap();
        let mut clock = String::from("Time (s),CH1 (V),CH2 (V)\n");
        for k in 0..100 {
            clock += &format!("{:.5},5.000,{:.3}\n", f64::from(k) * 1e-5, 3.3 * f64::from(k.min(50)) / 50.);
        }
        std::fs::write(dir.join("clock.csv"), clock).unwrap();
        dir
    }

    /// A window with the page open on `dir`, opened as a person does: the menu command asks for a folder, the dialog is
    /// answered with it, and the captures are read in the background. The dialog is the test platform's, answered by the
    /// test, not clicked.
    fn opened<'a>(cx: &'a mut gpui::TestAppContext, dir: &Path) -> (Entity<Volt>, &'a mut gpui::VisualTestContext) {
        cx.update(|cx| quarter_kit::settings::init("Voltage", &[], cx));
        let (v, cx) = cx.add_window_view(|window, cx| Volt::new(None, window, cx));
        v.update_in(cx, |v, w, cx| v.command("file.captures", w, cx));
        assert!(cx.did_prompt_for_paths(), "the command asks for a folder");
        let pick = dir.to_path_buf();
        cx.simulate_path_prompt_response(move |_| Some(vec![pick]));
        cx.run_until_parked();
        (v, cx)
    }

    /// What the window draws of the table, from the accessibility tree that it offers to screen readers (a test cannot
    /// read pixels): for each row of the Limits table its words, such as "clock.csv, CH1, Mean: FAIL", and whether the row is
    /// the picked one. The tree lists the rows in the order of the page.
    fn drawn(cx: &mut gpui::VisualTestContext) -> Vec<(String, bool)> {
        cx.simulate_accessibility_activation();
        cx.run_until_parked();
        let json = cx.update(|w, _| w.debug_a11y_tree_json()).expect("an accessibility tree");
        let v: serde_json::Value = serde_json::from_str(&json).unwrap();
        let nodes = v["nodes"].as_object().expect("nodes");
        let mut rows: Vec<(usize, String, bool)> = nodes.values().filter(|n| n["aria"]["role"] == "ListItem").filter_map(|n| {
            // "Name(\"verdict 3\")": the row's own number keeps the order of the page.
            let id = n["element_id"].as_str()?;
            let number = id.trim_start_matches("Name(\"verdict ").trim_end_matches("\")").parse().ok()?;
            Some((number, n["aria"]["label"].as_str().unwrap_or("").to_string(), n["aria"]["selected"] == true))
        }).collect();
        rows.sort();
        rows.into_iter().map(|r| (r.1, r.2)).collect()
    }

    /// The state behind the page: the verdicts in the order of the page, with the row of each, and the row that is picked.
    fn held(v: &Entity<Volt>, cx: &mut gpui::VisualTestContext) -> (Vec<(Option<usize>, &'static str)>, Option<usize>, Vec<String>) {
        v.read_with(cx, |v, cx| {
            let k = v.captures.as_ref().expect("the captures page is open");
            let b = k.bench.as_ref().expect("the captures are read");
            let words = sorted(b).into_iter().map(|(_, row, x)| (row, x.answer.word())).collect();
            (words, k.picked, k.chart.read(cx).curves.iter().map(|c| c.name.to_string()).collect())
        })
    }

    /// A person opens a folder of captures and sees the limits judged: FAIL first, then Not checked, then PASS. The table
    /// has the six rows, each says its result in words, and a screen reader hears the same words. Driven: the menu command
    /// "file.captures" and the answer to its folder dialog. Not driven: the dialog itself, and pixels (the words are read
    /// from the window's accessibility tree, the state from the window's own fields).
    #[gpui::test]
    fn opening_a_folder_of_captures_shows_fail_not_checked_and_pass(cx: &mut gpui::TestAppContext) {
        let dir = folder("verdicts");
        let (v, cx) = opened(cx, &dir);
        let (words, _, _) = held(&v, cx);
        assert_eq!(words.iter().map(|w| w.1).collect::<Vec<_>>(), ["FAIL", "Not checked", "PASS", "PASS", "PASS", "PASS"], "{words:?}");
        let shown: Vec<String> = drawn(cx).into_iter().map(|r| r.0).collect();
        assert_eq!(shown, [
            "clock.csv, CH1, Mean: FAIL",
            "rail.csv, CH2, Max: Not checked",
            "rail.csv, CH1, Mean: PASS",
            "clock.csv, CH1, Peak to peak: PASS",
            "rail.csv, CH1, Peak to peak: PASS",
            "clock.csv, CH2, Max: PASS",
        ].map(String::from), "{shown:#?}");
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    /// QA of 23 December: an agent tightens limits.txt after the folder was opened, and Hand over sent the PASS of the old
    /// limits with the checksum of the new file. Driven: the window's own `hand_over_captures`, not the button.
    #[gpui::test]
    fn limits_changed_behind_the_window_are_not_handed_over(cx: &mut gpui::TestAppContext) {
        let dir = folder("moved");
        let (v, cx) = opened(cx, &dir);
        std::fs::write(dir.join("limits.txt"), "CH1 max <= 3.2 V\n").unwrap();
        v.update(cx, |v, cx| v.hand_over_captures(cx));
        cx.run_until_parked();
        let said = v.read_with(cx, |v, _| v.notice.clone()).expect("a message");
        assert!(!said.1 && said.0.contains("limits.txt changed"), "{said:?}");
        assert!(!quarter_link::handover::place(&dir, "measured").exists(), "nothing was handed over");
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    /// QA of 23 December: a capture saved into the folder after it was opened was in no report and no handover, which
    /// said that all passed. Driven: the window's own `hand_over_captures` and `look_at_captures`, not the button.
    #[gpui::test]
    fn a_capture_saved_after_opening_is_read_before_anything_is_written(cx: &mut gpui::TestAppContext) {
        let dir = folder("late");
        let (v, cx) = opened(cx, &dir);
        let files = |v: &Entity<Volt>, cx: &mut gpui::VisualTestContext| v.read_with(cx, |v, _| v.captures.as_ref().unwrap().bench.as_ref().unwrap().files.len());
        assert_eq!(files(&v, cx), 2);
        std::fs::copy(dir.join("rail.csv"), dir.join("rail-2.csv")).unwrap();
        v.update(cx, |v, cx| v.hand_over_captures(cx));
        cx.run_until_parked();
        let said = v.read_with(cx, |v, _| v.notice.clone()).expect("a message");
        assert!(!said.1 && said.0.contains("captures in this folder changed"), "{said:?}");
        assert!(!quarter_link::handover::place(&dir, "measured").exists(), "nothing was handed over");
        assert_eq!(files(&v, cx), 3, "the new file is on the page");
        // Coming back to the window reads it too.
        std::fs::copy(dir.join("rail.csv"), dir.join("rail-3.csv")).unwrap();
        v.update(cx, |v, cx| v.look_at_captures(cx));
        cx.run_until_parked();
        assert_eq!(files(&v, cx), 4);
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    /// QA of 23 December: File, Open on TEK0001.isf said "was not opened", and a folder of only .isf files was a Verilog
    /// folder without Verilog. Driven: the window's own `open`, not the dialog.
    #[gpui::test]
    fn a_scope_file_and_a_folder_of_them_open_as_captures(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("voltage-ui-isf-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("firmware")).unwrap();
        std::fs::write(dir.join("firmware/app.bin"), [0u8, 0, 0, 0x20]).unwrap();
        std::fs::write(dir.join("TEK0001.isf"), voltage::isf::write("CH1", 1e-6, 0., 1e-3, 0., 0., 2, true, &[0, 1000, 2000, 1000])).unwrap();
        assert!(Volt::is_captures(&dir));
        assert!(!Volt::is_captures(&dir.join("firmware")), "a firmware image is no capture");
        cx.update(|cx| quarter_kit::settings::init("Voltage", &[], cx));
        let (v, cx) = cx.add_window_view(|window, cx| Volt::new(None, window, cx));
        for pick in [dir.join("TEK0001.isf"), dir.clone()] {
            v.update(cx, |v, cx| v.open(&pick, cx));
            cx.run_until_parked();
            let files = v.read_with(cx, |v, _| v.captures.as_ref().and_then(|k| k.bench.as_ref()).map(|b| b.files.iter().map(|f| f.name.clone()).collect::<Vec<_>>()));
            assert_eq!(files, Some(vec!["TEK0001.isf".to_string()]), "{}", pick.display());
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The row that is picked is the worst one at first, and a click on another row picks it: the row is marked as selected
    /// and the chart holds the curve of that row, and of no other. Driven: a real mouse click on the row, found by its place
    /// in the layout. Not driven: the pixels of the curve (the chart's curve is read from its state).
    #[gpui::test]
    fn a_click_on_a_row_picks_it_and_the_chart_shows_that_curve(cx: &mut gpui::TestAppContext) {
        let dir = folder("click");
        let (v, cx) = opened(cx, &dir);
        let (words, picked, curves) = held(&v, cx);
        assert_eq!(picked, Some(0), "the first row is the one that fails");
        assert_eq!(curves, ["clock.csv CH1"]);
        let selected = |cx: &mut gpui::VisualTestContext| drawn(cx).iter().enumerate().filter(|r| r.1.1).map(|r| r.0).collect::<Vec<_>>();
        assert_eq!(selected(cx), [0, 3], "the two verdicts of clock CH1 stand on the picked row");
        // The first verdict of the rail's CH1 (row 2 of the table of curves).
        let at = words.iter().position(|w| w.0 == Some(2)).expect("a verdict of rail CH1");
        let place = cx.debug_bounds(Box::leak(format!("verdict {at}").into_boxed_str())).expect("the row is laid out");
        cx.simulate_click(place.center(), gpui::Modifiers::none());
        cx.run_until_parked();
        let (_, picked, curves) = held(&v, cx);
        assert_eq!((picked, curves.as_slice()), (Some(2), ["rail.csv CH1".to_string()].as_slice()));
        let y = v.read_with(cx, |v, cx| v.captures.as_ref().unwrap().chart.read(cx).curves[0].y.clone());
        assert_eq!((y.len(), y.iter().cloned().fold(f64::MIN, f64::max)), (200, 3.31), "the samples of rail.csv, not of another file");
        assert_eq!(selected(cx), [2, 4], "the rail's two verdicts are the selected ones now");
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    /// 3V3 rises from 1 to 2 ms and 1V8 from 4 to 5 ms, in 5000 samples of 20 us: 90 % is at 1.9 and at 4.9 ms. The rows are 3V3 and
    /// 1V8. A limit on two rails is held after the others, so the verdicts by their number are: 0 PASS, 1 FAIL, 2 PASS, and 3, the
    /// order, FAIL. The page shows 1, 3, 0, 2.
    fn rails(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("voltage-ui-place-{}-{tag}", std::process::id())).join("board-01");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut rows = String::from("Time (s),3V3 (V),1V8 (V)\n");
        for k in 0..5000 {
            let ms = f64::from(k) * 0.02;
            rows += &format!("{:.6},{:.5},{:.5}\n", ms * 1e-3, 3.3 * (ms - 1.).clamp(0., 1.), 1.8 * (ms - 4.).clamp(0., 1.));
        }
        std::fs::write(dir.join("up.csv"), rows).unwrap();
        std::fs::write(dir.join("limits.txt"), "1V8 after 3V3 1..2 ms\n3V3 max <= 3.6 V\n1V8 max <= 1 V\n3V3 mean 0..5 V\n").unwrap();
        dir
    }

    /// A real mouse click on the verdict with this number on the page.
    fn click_result(at: usize, cx: &mut gpui::VisualTestContext) {
        let place = cx.debug_bounds(Box::leak(format!("verdict {at}").into_boxed_str())).expect("the row is laid out");
        cx.simulate_click(place.center(), gpui::Modifiers::none());
        cx.run_until_parked();
    }

    /// What the chart shows: its cursors, and the part of the axis in sight.
    fn seen(v: &Entity<Volt>, cx: &mut gpui::VisualTestContext) -> (Vec<f64>, (f64, f64)) {
        v.read_with(cx, |v, cx| {
            let chart = v.captures.as_ref().unwrap().chart.read(cx);
            (chart.cursors.clone(), chart.range())
        })
    }

    /// The number of the verdict that was clicked, and the sentence about its place.
    fn clicked(v: &Entity<Volt>, cx: &mut gpui::VisualTestContext) -> Option<(usize, String)> {
        v.read_with(cx, |v, _| {
            let k = v.captures.as_ref().unwrap();
            let b = k.bench.as_ref().unwrap();
            k.clicked.map(|n| (n, bench_out::place_says(b, &b.verdicts[n])))
        })
    }

    /// An order of two rails that fails: a click shows both curves, each in its colour, with a cursor on each crossing, and a
    /// part of the capture around them. Before the click the whole curve is shown, as before. Not driven: the pixels.
    #[gpui::test]
    fn a_click_on_the_order_shows_two_curves_and_two_cursors(cx: &mut gpui::TestAppContext) {
        let dir = rails("order");
        let (v, cx) = opened(cx, &dir);
        assert_eq!(held(&v, cx).2, ["up.csv 1V8"], "nothing is clicked yet");
        let (cursors, (a, z)) = seen(&v, cx);
        assert!(cursors.is_empty() && a == 0. && z > 0.0999, "the whole curve: {cursors:?}, {a} to {z}");
        click_result(1, cx);
        let (_, picked, curves) = held(&v, cx);
        assert_eq!((picked, curves), (Some(1), vec!["up.csv 1V8".to_string(), "up.csv 3V3".to_string()]));
        let inks = v.read_with(cx, |v, cx| v.captures.as_ref().unwrap().chart.read(cx).curves.iter().map(|c| c.ink).collect::<Vec<_>>());
        assert_ne!(inks[0], inks[1], "one colour each");
        let (cursors, (a, z)) = seen(&v, cx);
        assert!(cursors.len() == 2 && (cursors[0] - 0.0019).abs() < 1e-7 && (cursors[1] - 0.0049).abs() < 1e-7, "{cursors:?}");
        // The middle is 3.4 ms and three times the distance is 9 ms: from -1.1 ms, moved to where the file begins.
        assert!(a.abs() < 1e-9 && (z - 0.009).abs() < 1e-6, "{a} to {z}");
        assert!(cursors.iter().all(|t| *t > a && *t < z), "both cursors are in sight");
        assert_eq!(clicked(&v, cx), Some((3, "Decided at 1.90 ms on 3V3 and 4.90 ms on 1V8.".into())));
        assert!(cx.debug_bounds("place").is_some(), "the sentence is on the page");
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    /// The page sorts the verdicts, so the first row of the page is not the first limit. A click opens the one that stands in
    /// that row, with its own place. A mean has no one place, and the page says so.
    #[gpui::test]
    fn the_click_opens_the_verdict_that_was_clicked(cx: &mut gpui::TestAppContext) {
        let dir = rails("sorted");
        let (v, cx) = opened(cx, &dir);
        assert_eq!(held(&v, cx).0, [(Some(1), "FAIL"), (Some(1), "FAIL"), (Some(0), "PASS"), (Some(0), "PASS")]);
        // The highest value of 1V8 is there first at 5 ms, that of 3V3 at 2 ms.
        for (at, number, row, curve, place, says) in [(2, 0, 0, "up.csv 3V3", 0.002, "Decided at 2.00 ms."), (0, 1, 1, "up.csv 1V8", 0.005, "Decided at 5.00 ms.")] {
            click_result(at, cx);
            assert_eq!(clicked(&v, cx), Some((number, says.to_string())));
            let (_, picked, curves) = held(&v, cx);
            assert_eq!((picked, curves), (Some(row), vec![curve.to_string()]));
            let (cursors, (a, z)) = seen(&v, cx);
            assert!(cursors.len() == 1 && (cursors[0] - place).abs() < 1e-7 && place > a && place < z, "{cursors:?} in {a} to {z}");
        }
        click_result(3, cx);
        assert_eq!(clicked(&v, cx), Some((2, "This is over the whole capture, so there is no one place.".into())));
        let (cursors, (a, z)) = seen(&v, cx);
        assert!(cursors.is_empty() && a == 0. && z > 0.0999, "the whole curve: {cursors:?}, {a} to {z}");
        // Other limits are other verdicts: none of them is clicked.
        v.update(cx, |v, cx| v.judge(cx));
        assert_eq!(clicked(&v, cx), None);
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    /// A limit on a channel that the file does not have was held against nothing: a click says that there is no curve, and the
    /// curve that is shown stays. The message goes with the next click that has one.
    #[gpui::test]
    fn a_result_without_a_curve_says_so(cx: &mut gpui::TestAppContext) {
        let dir = folder("no-curve");
        let (v, cx) = opened(cx, &dir);
        let before = held(&v, cx);
        assert_eq!(before.0[1], (None, "Not checked"));
        click_result(1, cx);
        assert_eq!(v.read_with(cx, |v, _| v.notice.clone()), Some((NO_CURVE.to_string(), false)));
        assert_eq!(held(&v, cx), before);
        click_result(2, cx);
        assert_eq!(v.read_with(cx, |v, _| v.notice.clone()), None);
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    /// The scope saves over a capture while the window stays in front, and a click on a result then showed the curve of the old file. The
    /// new one has 1V8 going to 1.5 V. After that the file is removed. Driven: real mouse clicks. Nothing else looks at the folder.
    #[gpui::test]
    fn a_click_after_the_file_changed_never_leaves_the_old_curve(cx: &mut gpui::TestAppContext) {
        let dir = rails("changed");
        let (v, cx) = opened(cx, &dir);
        let top = |cx: &mut gpui::VisualTestContext| v.read_with(cx, |v, cx| v.captures.as_ref().unwrap().chart.read(cx).curves[0].y.iter().cloned().fold(f64::MIN, f64::max));
        let notice = |cx: &mut gpui::VisualTestContext| v.read_with(cx, |v, _| v.notice.clone());
        click_result(0, cx);
        assert_eq!((held(&v, cx).2, top(cx), notice(cx)), (vec!["up.csv 1V8".to_string()], 1.8, None), "the file is the same");
        // The last column is 1V8: the 1.8 V that it stays at becomes 1.5 V.
        let old = std::fs::read_to_string(dir.join("up.csv")).unwrap();
        std::fs::write(dir.join("up.csv"), old.replace(",1.80000\n", ",1.50000\n")).unwrap();
        click_result(0, cx);
        assert_eq!(notice(cx), Some((READ_AGAIN.to_string(), false)));
        assert_eq!((held(&v, cx).2, clicked(&v, cx)), (vec!["up.csv 1V8".to_string()], None));
        assert!(top(cx) < 1.8 && seen(&v, cx).0.is_empty(), "the curve of the new file, and no cursor of the old one: {}", top(cx));
        // Once more, as the message says: now it is the result of the new file.
        click_result(0, cx);
        assert!(notice(cx).is_none() && clicked(&v, cx).is_some() && seen(&v, cx).0.len() == 1);
        // A different capture takes its place, so that the folder is still one of captures.
        std::fs::remove_file(dir.join("up.csv")).unwrap();
        std::fs::write(dir.join("down.csv"), &old).unwrap();
        click_result(0, cx);
        assert_eq!((notice(cx), held(&v, cx).2), (Some((READ_AGAIN.to_string(), false)), vec!["down.csv 1V8".to_string()]));
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    /// The folder is gone, as with a drive that was pulled out: there is nothing to read again, so no curve is shown and the page says
    /// why. When it is back as it was, a click shows the curve again.
    #[gpui::test]
    fn a_click_when_the_folder_is_gone_shows_no_curve(cx: &mut gpui::TestAppContext) {
        let dir = rails("gone");
        let (v, cx) = opened(cx, &dir);
        let lost = |cx: &mut gpui::VisualTestContext| v.read_with(cx, |v, _| v.captures.as_ref().unwrap().lost.clone());
        let away = dir.with_file_name("away");
        std::fs::rename(&dir, &away).unwrap();
        click_result(0, cx);
        assert!(lost(cx).is_some(), "the page shows the curve only when this is empty");
        std::fs::rename(&away, &dir).unwrap();
        click_result(0, cx);
        assert_eq!((lost(cx), clicked(&v, cx).map(|x| x.0)), (None, Some(1)));
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    /// Scale plan of 24 December: a capture that changes while the person chooses a name for the report. Its size stays the
    /// same, so only the sum can tell. No file is written, and the page shows the folder as it is. Driven: the window's own
    /// `write_captures` and the answer to its dialog.
    #[gpui::test]
    fn a_capture_changed_while_the_name_is_chosen_blocks_the_report(cx: &mut gpui::TestAppContext) {
        let dir = folder("meanwhile");
        let (v, cx) = opened(cx, &dir);
        let to = dir.parent().unwrap().join("report.html");
        let choose = |cx: &mut gpui::VisualTestContext| {
            v.update(cx, |v, cx| v.write_captures(As::Page, cx));
            cx.run_until_parked();
            assert!(cx.did_prompt_for_new_path(), "the captures are the same, so a name is asked for");
        };
        choose(cx);
        let clock = std::fs::read_to_string(dir.join("clock.csv")).unwrap();
        std::fs::write(dir.join("clock.csv"), clock.replacen("5.000", "3.300", 1)).unwrap();
        let name = to.clone();
        cx.simulate_new_path_selection(move |_| Some(name));
        cx.run_until_parked();
        let said = v.read_with(cx, |v, _| v.notice.clone()).expect("a message");
        assert!(!said.1 && said.0.starts_with("Not saved") && said.0.contains("changed"), "{said:?}");
        assert!(!to.exists(), "a report of the old captures was written");
        // The page has the new ones now, and their report is written.
        choose(cx);
        let name = to.clone();
        cx.simulate_new_path_selection(move |_| Some(name));
        cx.run_until_parked();
        assert!(std::fs::read_to_string(&to).unwrap().contains(&quarter_report::sha256(&std::fs::read(dir.join("clock.csv")).unwrap())[..12]), "the sum of the new file is in the report");
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    /// "Handed over as SN-1, 0 not checked" stayed on the page after the captures under it had changed; and Save report
    /// pressed while they were read did nothing at all.
    #[gpui::test]
    fn an_old_handover_says_so_and_an_early_press_is_answered(cx: &mut gpui::TestAppContext) {
        let dir = folder("outdated");
        let (v, cx) = opened(cx, &dir);
        v.update(cx, |v, _| v.captures.as_mut().unwrap().handed = Some("Handed over as SN-1: 6 rows, 0 not checked.".into()));
        std::fs::copy(dir.join("rail.csv"), dir.join("rail-2.csv")).unwrap();
        v.update(cx, |v, cx| v.look_at_captures(cx));
        cx.run_until_parked();
        let handed = v.read_with(cx, |v, _| v.captures.as_ref().unwrap().handed.clone().unwrap_or_default());
        assert!(handed.ends_with("hand over again."), "{handed}");
        let again = dir.clone();
        v.update(cx, |v, cx| {
            v.open_captures(&again, cx);
            v.write_captures(As::Page, cx);
            assert!(v.notice.as_ref().is_some_and(|n| n.0.contains("still being read")), "{:?}", v.notice);
        });
        cx.run_until_parked();
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    /// Stop while the captures are read, and while a handover is made: nothing is shown as checked and nothing is written.
    #[gpui::test]
    fn what_was_stopped_is_not_checked_and_writes_nothing(cx: &mut gpui::TestAppContext) {
        let dir = folder("stopped");
        let (v, cx) = opened(cx, &dir);
        v.update(cx, |v, cx| {
            v.hand_over_captures(cx);
            v.stop_saving(cx);
        });
        cx.run_until_parked();
        assert_eq!(v.read_with(cx, |v, _| v.notice.clone()), Some(("Stopped. Nothing was written.".to_string(), false)));
        assert!(!quarter_link::handover::place(&dir, "measured").exists());
        let again = dir.clone();
        v.update(cx, |v, cx| {
            v.open_captures(&again, cx);
            v.stop_reading(cx);
        });
        cx.run_until_parked();
        assert!(v.read_with(cx, |v, _| v.captures.is_none() && v.notice.as_ref().is_some_and(|n| !n.1 && n.0.starts_with("Not checked"))));
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    /// Limits that came back are not lost when the reading is stopped before its end: they come back once more.
    #[gpui::test]
    fn limits_that_came_back_outlive_a_stopped_reading(cx0: &mut gpui::TestAppContext) {
        let dir = folder("draft-stop");
        let drafts = dir.with_file_name("drafts-kept");
        let file = dir.join("limits.txt");
        let was = std::fs::read_to_string(&file).unwrap();
        let typed = format!("{was}CH1 max <= 9 V\n");
        quarter_kit::drafts::keep(&drafts, &file, &typed, &was).unwrap();
        cx0.update(|cx| quarter_kit::settings::init("Voltage", &[], cx));
        let (v, cx) = cx0.add_window_view(|window, cx| Volt::new(None, window, cx));
        v.update(cx, |v, cx| {
            v.drafts.dir = Some(drafts.clone());
            v.open_captures(&dir, cx);
            v.stop_reading(cx);
        });
        cx.run_until_parked();
        cx.executor().advance_clock(std::time::Duration::from_millis(1500));
        cx.run_until_parked();
        assert!(v.read_with(cx, |v, _| v.captures.is_none()));
        v.update(cx, |v, cx| v.open_captures(&dir, cx));
        cx.run_until_parked();
        assert_eq!(typed_limits(&v, cx).0, typed);
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    /// The work of this page stays off the window's thread: a whole folder is read or summed only inside a job.
    #[test]
    fn no_capture_is_read_in_a_click() {
        let code = include_str!("captures.rs").split("#[cfg(test)]").next().unwrap();
        assert!(!code.contains("bench::read(") && !code.contains("bench_out::hand_over("), "these read every capture and cannot be stopped");
        assert_eq!(code.matches("handover::read(").count(), 1, "it sums every file of the handover: only in the job that opens the folder");
    }

    /// Made-up captures of two channels, for the measuring test. 10 MB in 5 files, so that a test build is done within a
    /// minute; `QUARTER_LARGE_MB=500` makes 50 files of that size together.
    fn large(tag: &str) -> PathBuf {
        let (mb, files) = match std::env::var("QUARTER_LARGE_MB").ok().and_then(|m| m.parse::<usize>().ok()) { Some(m) => (m, 50), None => (10, 5) };
        let dir = std::env::temp_dir().join(format!("voltage-ui-large-{}-{tag}", std::process::id())).join("rail-power");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("limits.txt"), "CH1 max <= 4 V\nCH2 max <= 1 V\n").unwrap();
        for f in 0..files {
            let mut text = String::from("Time (s),CH1 (V),CH2 (V)\n");
            let mut k = 0u32;
            while text.len() < mb * 1_000_000 / files {
                text += &format!("{:.7},{:.4},{:.4}\n", f64::from(k) * 1e-6, 3.3 + f64::from(k % 7) * 0.01 + f64::from(f as u32) * 1e-3, f64::from(k % 100) * 0.02);
                k += 1;
            }
            std::fs::write(dir.join(format!("capture-{f:02}.csv")), text).unwrap();
        }
        dir
    }

    /// How long the window's own thread is held by a click. A test has one thread, so what is put aside for the background is
    /// not in the number: only what the click does itself.
    fn click(what: &str, v: &Entity<Volt>, cx: &mut gpui::VisualTestContext, act: impl FnOnce(&mut Volt, &mut Context<Volt>)) -> (String, u128) {
        let from = std::time::Instant::now();
        v.update(cx, act);
        let ms = from.elapsed().as_millis();
        eprintln!("MEASURED voltage {what}: the window's thread was held for {ms} ms");
        (what.to_string(), ms)
    }

    /// A test that hands over for real puts the remembered folder of the boards back. One such test at a time, or one would
    /// keep the folder of the other as that of the person.
    static BOARDS: std::sync::Mutex<()> = std::sync::Mutex::new(());

    /// Scale plan of 24 December, F1: Save report and Hand over read, parsed and measured every capture again in the click,
    /// and opening a folder that was handed over summed every file of it. Driven: the window's own functions, not the buttons.
    #[gpui::test]
    fn a_large_folder_never_holds_the_window(cx: &mut gpui::TestAppContext) {
        let dir = large("held");
        // The folder of the boards that the person of this computer handed over last is put back at the end.
        let _alone = BOARDS.lock().unwrap_or_else(|e| e.into_inner());
        let memory = quarter_link::cards_dir().map(|c| quarter_link::handover::boards_memory(&c));
        let before = memory.as_ref().and_then(|f| std::fs::read(f).ok());
        let (v, cx) = opened(cx, &dir);
        let mut all = vec![];
        all.push(click("copy the result", &v, cx, |v, cx| v.write_captures(As::Text, cx)));
        cx.run_until_parked();
        assert!(cx.read_from_clipboard().and_then(|c| c.text()).is_some_and(|t| t.contains("CH2")), "the result was copied");
        all.push(click("hand over", &v, cx, |v, cx| v.hand_over_captures(cx)));
        cx.run_until_parked();
        assert!(quarter_link::handover::place(&dir, "measured").exists(), "it was handed over");
        let again = dir.clone();
        all.push(click("open a folder that was handed over", &v, cx, move |v, cx| v.open_captures(&again, cx)));
        cx.run_until_parked();
        let words: Vec<&str> = held(&v, cx).0.iter().map(|w| w.1).collect();
        assert!(words.contains(&"FAIL") && words.contains(&"PASS") && !words.contains(&"Not checked"), "{words:?}");
        // Holding the limits again stays on the window's thread: it is what typing in the limits does.
        click("hold the limits again", &v, cx, |v, cx| v.judge(cx));
        if let Some(f) = memory {
            let _ = match before { Some(was) => std::fs::write(f, was), None => std::fs::remove_file(f) };
        }
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
        assert!(all.iter().all(|a| a.1 <= 100), "a click held the window for more than 100 ms: {all:?}");
    }

    /// The full run of 27 December: a click beside a dense curve held the window for 267 ms in a debug build, and painted the same
    /// chart again. Driven: the window's own `write_captures`, not the button. A mouse click on the button still paints the chart, because
    /// GPUI then draws every view again. No clock here: a chart that is painted holds on to the numbers that it was painted from. So it gets other ones, and the window is
    /// not told of them.
    #[gpui::test]
    fn a_click_beside_the_chart_does_not_paint_it_again(cx: &mut gpui::TestAppContext) {
        let dir = folder("chart-stays");
        let (v, cx) = opened(cx, &dir);
        let chart = v.read_with(cx, |v, _| v.captures.as_ref().unwrap().chart.clone());
        let y = chart.update(cx, |c, _| {
            let y = std::rc::Rc::new(vec![0.; c.curves[0].x.len()]);
            c.curves[0].y = y.clone();
            y
        });
        assert_eq!(std::rc::Rc::strong_count(&y), 2, "the curve has them, and this test");
        v.update(cx, |v, cx| v.write_captures(As::Text, cx));
        cx.run_until_parked();
        assert!(cx.read_from_clipboard().is_some(), "the result was copied");
        assert_eq!(std::rc::Rc::strong_count(&y), 2, "the chart was painted again");
        chart.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        assert!(std::rc::Rc::strong_count(&y) > 2, "a chart that says it changed is painted");
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    /// A window whose unsaved work is kept in `drafts`, with the captures of `dir` open.
    fn keeping<'a>(cx: &'a mut gpui::TestAppContext, drafts: &Path, dir: &Path) -> (Entity<Volt>, &'a mut gpui::VisualTestContext) {
        cx.update(|cx| quarter_kit::settings::init("Voltage", &[], cx));
        let (v, cx) = cx.add_window_view(|window, cx| Volt::new(None, window, cx));
        v.update(cx, |v, cx| {
            v.drafts.dir = Some(drafts.into());
            v.open_captures(dir, cx);
        });
        cx.run_until_parked();
        (v, cx)
    }

    fn typed_limits(v: &Entity<Volt>, cx: &mut gpui::VisualTestContext) -> (String, String) {
        v.read_with(cx, |v, cx| (v.captures.as_ref().unwrap().limits.read(cx).text().to_string(), v.notice.clone().map(|n| n.0).unwrap_or_default()))
    }

    /// The rehearsal of 25 December, point 1: help and fields never gave way, and the box of the limits had three lines in
    /// the first window and none in a low one. Driven: the text is set as a screen reader does, not typed.
    #[gpui::test]
    fn the_box_of_the_limits_shows_the_line_that_is_typed_in_the_smallest_window(cx: &mut gpui::TestAppContext) {
        let dir = folder("low");
        let (v, cx) = opened(cx, &dir);
        let area = v.read_with(cx, |v, _| v.captures.as_ref().unwrap().limits.clone());
        let twelve: String = (0..12).map(|n| format!("CH1 max <= {}.5 V\n", n + 5)).collect();
        for high in [600., 700., 1000.] {
            cx.simulate_resize(gpui::size(px(960.), px(high)));
            cx.run_until_parked();
            for last in ["C", "CH1 mean 3.3 V", "accuracy 3"] {
                area.update(cx, |a, cx| a.set_by_automation(&format!("{twelve}{last}"), cx));
                cx.run_until_parked();
                let place = cx.debug_bounds("limits-box").expect("the box is laid out").size.height;
                assert!(place >= px(BOX - 1.), "{high} high, {last}: the box has {place:?}");
                let message = cx.debug_bounds("bad-limits").expect("the wrong line is named").size.height;
                assert!(message <= px(MESSAGE + 1.), "{message:?}");
                let (room, down) = v.read_with(cx, |v, _| { let k = v.captures.as_ref().unwrap(); (f32::from(k.rolled.bounds().size.height), -f32::from(k.rolled.offset().y)) });
                let line = INSET + 12. * LINE;
                assert!(down <= line && line + LINE <= down + room, "{high} high, {last}: from {down}, {room} high");
            }
        }
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    /// Point 2: every result went away with the first letter of a new line. Now they stay, the line is named, and no PASS is
    /// left when the line may be one on the accuracy.
    #[gpui::test]
    fn a_half_written_line_leaves_the_results_of_the_others(cx: &mut gpui::TestAppContext) {
        let dir = folder("half");
        let (v, cx) = opened(cx, &dir);
        let before = held(&v, cx).0;
        let was = std::fs::read_to_string(dir.join("limits.txt")).unwrap();
        let area = v.read_with(cx, |v, _| v.captures.as_ref().unwrap().limits.clone());
        let typed = |last: &str, cx: &mut gpui::VisualTestContext| {
            area.update(cx, |a, cx| a.set_by_automation(&format!("{was}{last}"), cx));
            cx.run_until_parked();
            (held(&v, cx).0, v.read_with(cx, |v, _| v.captures.as_ref().unwrap().message()))
        };
        let (now, said) = typed("CH1 mea", cx);
        assert_eq!(now, before);
        assert!(said.is_some_and(|s| s.starts_with("Line ") && s.contains("The other lines are checked")));
        let (now, said) = typed("acuracy 3 %", cx);
        assert_eq!(now.len(), before.len());
        assert!(now.iter().all(|w| w.1 != "PASS") && now.iter().any(|w| w.1 == "FAIL"), "{now:?}");
        assert!(said.is_some_and(|s| s.contains("as of the last complete limits")));
        // A report is still refused.
        v.update(cx, |v, cx| v.write_captures(As::Page, cx));
        cx.run_until_parked();
        assert!(!cx.did_prompt_for_new_path() && v.read_with(cx, |v, _| v.notice.clone()).is_some_and(|n| !n.1 && n.0.contains("cannot be read")));
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    /// The first limit that a person types has no other results beside it. The message spoke of them, and of limits that were
    /// complete before.
    #[gpui::test]
    fn the_first_limit_with_a_mistake_speaks_of_no_other_result(cx: &mut gpui::TestAppContext) {
        let dir = folder("first-limit");
        std::fs::remove_file(dir.join("limits.txt")).unwrap();
        let (v, cx) = opened(cx, &dir);
        let area = v.read_with(cx, |v, _| v.captures.as_ref().unwrap().limits.clone());
        // The first may be a setting and the second is only a limit.
        for (typed, reason) in [("3.3V", "write a channel"), ("CH1 max < 3.6 V", "write CH1 max <= 3.6 V")] {
            area.update(cx, |a, cx| a.set_by_automation(typed, cx));
            cx.run_until_parked();
            assert!(held(&v, cx).0.is_empty(), "{typed}");
            let said = v.read_with(cx, |v, _| v.captures.as_ref().unwrap().message()).unwrap_or_default();
            assert!(said.starts_with("Line 1 was not read, so nothing is checked yet. Reason: ") && said.contains(reason), "{said}");
        }
        area.update(cx, |a, cx| a.set_by_automation("CH1 max <= 3.6 V", cx));
        cx.run_until_parked();
        assert!(!held(&v, cx).0.is_empty() && v.read_with(cx, |v, _| v.captures.as_ref().unwrap().message()).is_none());
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    /// Point 8: the second folder opened with no limits, and they were typed again. The button fills the box and checks;
    /// nothing is filled without it, and no file is written. Driven: a real mouse click on the button.
    #[gpui::test]
    fn the_next_folder_takes_the_limits_of_the_last_one_only_when_asked(cx: &mut gpui::TestAppContext) {
        let dir = folder("next");
        let next = dir.with_file_name("board-02");
        std::fs::create_dir_all(&next).unwrap();
        std::fs::copy(dir.join("rail.csv"), next.join("rail.csv")).unwrap();
        let (v, cx) = opened(cx, &dir);
        assert!(cx.debug_bounds("use-limits").is_none(), "this folder has limits");
        v.update(cx, |v, cx| v.open_captures(&next, cx));
        cx.run_until_parked();
        assert_eq!(typed_limits(&v, cx).0, "", "nothing is filled in by itself");
        assert!(held(&v, cx).0.is_empty());
        let button = cx.debug_bounds("use-limits").expect("the limits of the last folder are offered");
        cx.simulate_click(button.center(), gpui::Modifiers::none());
        cx.run_until_parked();
        let (text, said) = typed_limits(&v, cx);
        assert_eq!(text, std::fs::read_to_string(dir.join("limits.txt")).unwrap().replace("\r\n", "\n"));
        assert!(said.contains("board-01") && !held(&v, cx).0.is_empty(), "{said}");
        assert!(!next.join("limits.txt").exists(), "nothing was written");
        assert!(cx.debug_bounds("use-limits").is_none(), "the box is not empty any more");
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    #[test]
    fn the_line_that_was_typed_in_is_found() {
        assert_eq!(typed_lines("", "C"), (0, 0));
        assert_eq!(typed_lines("a\nb\n", "a\nb\nC"), (2, 2));
        assert_eq!(typed_lines("a\nb\nc", "a\nbx\nc"), (1, 1));
        assert_eq!(typed_lines("a\nbx\nc", "a\nb\nc"), (1, 1));
        // Enter in front of an empty line: one of the two.
        assert_eq!(typed_lines("a\n", "a\n\n"), (1, 2));
        assert_eq!(typed_lines("µ", "Ω"), (0, 0));
    }

    /// Limits typed and not saved are kept, the window goes without a question as when the power does, and the next one
    /// that opens the folder has them again. limits.txt is not touched. When it changed meanwhile, that is said, and the
    /// first Save does not write over it.
    #[gpui::test]
    fn typed_limits_come_back_after_a_crash(cx0: &mut gpui::TestAppContext) {
        let dir = folder("draft");
        let drafts = dir.with_file_name("drafts-kept");
        let file = dir.join("limits.txt");
        let was = std::fs::read_to_string(&file).unwrap();
        let typed = format!("{was}CH1 max <= 9 V\n");
        {
            let (v, cx) = keeping(cx0, &drafts, &dir);
            let area = v.read_with(cx, |v, _| v.captures.as_ref().unwrap().limits.clone());
            area.update(cx, |a, cx| a.set_by_automation(&typed, cx));
            cx.run_until_parked();
            cx.executor().advance_clock(std::time::Duration::from_millis(1500));
            cx.run_until_parked();
            cx.update(|w, _| w.remove_window());
        }
        cx0.run_until_parked();
        {
            let (v, cx) = keeping(cx0, &drafts, &dir);
            let (text, said) = typed_limits(&v, cx);
            assert_eq!(text, typed);
            assert!(said.contains("is back") && !said.contains("changed on disk"), "{said}");
            assert_eq!(std::fs::read_to_string(&file).unwrap(), was, "nothing was written to the file");
            cx.update(|w, _| w.remove_window());
        }
        cx0.run_until_parked();
        let other = "CH1 max <= 1 V\n";
        std::fs::write(&file, other).unwrap();
        let (v, cx) = keeping(cx0, &drafts, &dir);
        let (text, said) = typed_limits(&v, cx);
        assert_eq!(text, typed);
        assert!(said.contains("changed on disk"), "{said}");
        v.update(cx, |v, cx| v.save_limits(cx));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), other, "the first Save asks");
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    /// Five captures of one test. CH1 of board-3 goes to 3.9 V and that of the others to 3.3 V, and CH2 is the same in all.
    fn five(tag: &str, limits: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("voltage-ui-odd-{}-{tag}", std::process::id())).join("run-12");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for (n, top) in [3.3, 3.3, 3.9, 3.3, 3.3].into_iter().enumerate() {
            let text = (0..500).fold("Time (s),CH1 (V),CH2 (V)\n".to_string(), |a, i| a + &format!("{:e},{},{}\n", f64::from(i) * 1e-5, if i % 100 < 50 { 0. } else { top }, i % 40));
            std::fs::write(dir.join(format!("board-{}.csv", n + 1)), text).unwrap();
        }
        std::fs::write(dir.join("limits.txt"), limits).unwrap();
        dir
    }

    /// A real mouse click on the part with this name.
    fn press(name: &'static str, cx: &mut gpui::VisualTestContext) {
        let place = cx.debug_bounds(name).unwrap_or_else(|| panic!("{name} is not drawn"));
        cx.simulate_click(place.center(), gpui::Modifiers::none());
        cx.run_until_parked();
    }

    /// The table of the captures: what it is of, the first capture, and whether that one is called different.
    fn table(v: &Entity<Volt>, cx: &mut gpui::VisualTestContext) -> (String, String, bool) {
        v.read_with(cx, |v, _| {
            let o = v.captures.as_ref().unwrap().odd.as_ref().expect("the table is on show");
            (o.title(), o.lines[0].name.clone(), o.lines[0].different)
        })
    }

    fn count(v: &Entity<Volt>, cx: &mut gpui::VisualTestContext, word: &str) -> usize {
        held(v, cx).0.iter().filter(|x| x.1 == word).count()
    }

    fn unsaved(v: &Entity<Volt>, cx: &mut gpui::VisualTestContext) -> bool {
        v.read_with(cx, |v, cx| v.captures.as_ref().unwrap().dirty(cx))
    }

    /// Everything here is clicked. The number of the limit is written into the box as a screen reader does it, not typed.
    #[gpui::test]
    fn the_different_capture_is_first_and_a_click_starts_a_limit(cx: &mut gpui::TestAppContext) {
        let dir = five("first", "CH2 max <= 50 V\n");
        let (v, cx) = opened(cx, &dir);
        press("odd-one", cx);
        assert_eq!((table(&v, cx).0, table(&v, cx).2), ("CH2 max".to_string(), false), "the channel of the curve on show, and it is the same in all");
        press("odd-channel CH1", cx);
        assert_eq!(table(&v, cx), ("CH1 max".to_string(), "board-3.csv".to_string(), true));
        press("odd 0", cx);
        assert_eq!(held(&v, cx).2, ["board-3.csv CH1"], "a click on a line shows its curve");
        press("odd-what lowest", cx);
        assert_eq!((table(&v, cx).0, table(&v, cx).2), ("CH1 min".to_string(), false));
        press("odd-what highest", cx);
        press("odd-limit", cx);
        assert_eq!(typed_limits(&v, cx).0, "CH2 max <= 50 V\nCH1 max ", "the other limit stays, and no number is made up");
        let area = v.read_with(cx, |v, _| v.captures.as_ref().unwrap().limits.clone());
        assert!(cx.update(|w, cx| area.read(cx).focus_handle(cx).is_focused(w)), "the rest can be typed at once");
        assert_eq!(std::fs::read_to_string(dir.join("limits.txt")).unwrap(), "CH2 max <= 50 V\n", "no file is written");
        area.update(cx, |a, cx| a.set_by_automation("CH2 max <= 50 V\nCH1 max <= 3.6 V", cx));
        cx.run_until_parked();
        assert_eq!((count(&v, cx, "FAIL"), count(&v, cx, "PASS"), table(&v, cx).1.as_str()), (1, 9, "board-3.csv"), "the limit is checked, and the table stays");
        press("odd-one", cx);
        assert!(v.read_with(cx, |v, _| v.captures.as_ref().unwrap().odd.is_none()), "back to the results");
        assert!(cx.debug_bounds("verdict 0").is_some());
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    /// An agent tightens limits.txt while the folder is open. The PASS of the old limits stayed on the page and went into the
    /// report. Driven: the window's own `look_at_captures`, which it calls when it comes back, and `write_captures`.
    #[gpui::test]
    fn limits_changed_on_disk_are_read_again_and_no_old_pass_is_reported(cx: &mut gpui::TestAppContext) {
        let dir = five("tighter", "CH1 max <= 5 V\n");
        let (v, cx) = opened(cx, &dir);
        assert_eq!(count(&v, cx, "PASS"), 5);
        let new = "CH1 max <= 3.6 V\n";
        std::fs::write(dir.join("limits.txt"), new).unwrap();
        v.update(cx, |v, cx| v.look_at_captures(cx));
        cx.run_until_parked();
        let (text, said) = typed_limits(&v, cx);
        assert!(text == new && said.contains("limits.txt changed on disk"), "{text:?} {said}");
        assert_eq!((count(&v, cx, "FAIL"), count(&v, cx, "PASS"), unsaved(&v, cx)), (1, 4, false));
        // The window never lost the focus this time.
        std::fs::write(dir.join("limits.txt"), "CH1 max <= 3 V\n").unwrap();
        v.update(cx, |v, cx| v.write_captures(As::Page, cx));
        cx.run_until_parked();
        assert!(!cx.did_prompt_for_new_path(), "a report of the old limits was about to be written");
        assert!(typed_limits(&v, cx).1.contains("Nothing was written"), "{}", typed_limits(&v, cx).1);
        assert_eq!(count(&v, cx, "FAIL"), 5);
        v.update(cx, |v, cx| v.write_captures(As::Page, cx));
        cx.run_until_parked();
        assert!(cx.did_prompt_for_new_path(), "the results were seen, so the report is made");
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    /// limits.txt changes, and later it is gone, while something else is typed in the box: the box is never replaced.
    #[gpui::test]
    fn typed_limits_outlive_a_change_of_the_file(cx: &mut gpui::TestAppContext) {
        let dir = five("typed", "CH1 max <= 5 V\n");
        let file = dir.join("limits.txt");
        let (v, cx) = opened(cx, &dir);
        let typed = "CH1 max <= 5.5 V\n";
        let area = v.read_with(cx, |v, _| v.captures.as_ref().unwrap().limits.clone());
        area.update(cx, |a, cx| a.set_by_automation(typed, cx));
        cx.run_until_parked();
        let other = "CH1 max <= 3.6 V\n";
        std::fs::write(&file, other).unwrap();
        v.update(cx, |v, cx| v.look_at_captures(cx));
        cx.run_until_parked();
        let under = v.read_with(cx, |v, _| v.captures.as_ref().unwrap().message());
        assert!(typed_limits(&v, cx).0 == typed && unsaved(&v, cx) && under.as_deref() == Some(NOT_THE_FILE), "{under:?}");
        v.update(cx, |v, cx| v.save_limits(cx));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), other, "the first Save asks");
        v.update(cx, |v, cx| v.save_limits(cx));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), typed);
        assert!(!unsaved(&v, cx));
        std::fs::remove_file(&file).unwrap();
        v.update(cx, |v, cx| v.look_at_captures(cx));
        cx.run_until_parked();
        assert!(typed_limits(&v, cx).0 == typed && unsaved(&v, cx), "the only list that is left is not thrown away");
        v.update(cx, |v, cx| v.save_limits(cx));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), typed);
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    /// `1V8 after 3V3` can be the rest of `1V8 after 3V3 1..2 ms` in a file that was cut off. The command refuses it, and the
    /// window said PASS.
    #[gpui::test]
    fn a_last_line_without_its_end_is_not_checked_until_it_is_saved(cx: &mut gpui::TestAppContext) {
        let dir = rails("open-end");
        let file = dir.join("limits.txt");
        std::fs::write(&file, "3V3 max <= 3.6 V\n1V8 after 3V3").unwrap();
        let (v, cx) = opened(cx, &dir);
        assert_eq!(count(&v, cx, "PASS"), 0);
        assert!(v.read_with(cx, |v, _| v.captures.as_ref().unwrap().message()).is_some_and(|m| m.contains("no line break")));
        // Save says that the list is whole.
        v.update(cx, |v, cx| v.save_limits(cx));
        cx.run_until_parked();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "3V3 max <= 3.6 V\n1V8 after 3V3\n");
        assert_eq!((count(&v, cx, "PASS"), unsaved(&v, cx)), (2, false));
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    /// A `git checkout` or an editor removes limits.txt and then writes a tighter one. Nobody typed, so the new list goes into the box.
    /// The old one stayed there as if it was typed, with its PASS.
    #[gpui::test]
    fn a_list_that_was_gone_for_a_moment_is_read_when_it_is_back(cx: &mut gpui::TestAppContext) {
        let dir = five("back", "CH1 max <= 5 V\n");
        let file = dir.join("limits.txt");
        let (v, cx) = opened(cx, &dir);
        assert_eq!(count(&v, cx, "PASS"), 5);
        // By the clock, which needs two looks for each change.
        std::fs::remove_file(&file).unwrap();
        look(&v, cx);
        assert_eq!(count(&v, cx, "PASS"), 0, "nothing passes while the file moves");
        look(&v, cx);
        assert_eq!((count(&v, cx, "PASS"), unsaved(&v, cx)), (5, true), "the box has the only copy, so closing asks");
        assert!(typed_limits(&v, cx).1.contains(GONE), "{}", typed_limits(&v, cx).1);
        std::fs::write(&file, "CH1 max <= 3.6 V\n").unwrap();
        look(&v, cx);
        assert_eq!(count(&v, cx, "PASS"), 0, "nothing passes by the old list while the new one is written");
        look(&v, cx);
        assert_eq!((typed_limits(&v, cx).0.as_str(), count(&v, cx, "FAIL"), count(&v, cx, "PASS"), unsaved(&v, cx)), ("CH1 max <= 3.6 V\n", 1, 4, false));
        // When the window comes to the front, with an empty file in between.
        for between in [None, Some("")] {
            std::fs::write(&file, "CH1 max <= 5.0 V\n").unwrap();
            v.update(cx, |v, cx| v.look_at_captures(cx));
            cx.run_until_parked();
            assert_eq!(count(&v, cx, "PASS"), 5);
            std::fs::remove_file(&file).unwrap();
            v.update(cx, |v, cx| v.look_at_captures(cx));
            cx.run_until_parked();
            if let Some(t) = between {
                std::fs::write(&file, t).unwrap();
                v.update(cx, |v, cx| v.look_at_captures(cx));
                cx.run_until_parked();
            }
            std::fs::write(&file, "CH1 max <= 3 V\n").unwrap();
            v.update(cx, |v, cx| v.look_at_captures(cx));
            cx.run_until_parked();
            assert_eq!((typed_limits(&v, cx).0.as_str(), count(&v, cx, "FAIL"), unsaved(&v, cx)), ("CH1 max <= 3 V\n", 5, false), "{between:?}");
        }
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    /// limits.txt was gone when the app stopped, and nobody had typed. The old list came back over the newer file, and its PASS was
    /// shown. It comes back only while there is no other list. What was typed while the file was gone still comes back.
    #[gpui::test]
    fn a_kept_list_that_nobody_typed_does_not_cover_a_new_file(cx0: &mut gpui::TestAppContext) {
        let new = "CH1 max <= 3.6 V\n";
        for way in ["newer", "later", "typed"] {
            let dir = five(&format!("gone-crash-{way}"), "CH1 max <= 5 V\r\n");
            let drafts = dir.with_file_name("drafts-kept");
            let file = dir.join("limits.txt");
            {
                let (v, cx) = keeping(cx0, &drafts, &dir);
                assert_eq!(count(&v, cx, "PASS"), 5);
                std::fs::remove_file(&file).unwrap();
                v.update(cx, |v, cx| v.look_at_captures(cx));
                cx.run_until_parked();
                if way == "typed" {
                    let area = v.read_with(cx, |v, _| v.captures.as_ref().unwrap().limits.clone());
                    area.update(cx, |a, cx| a.set_by_automation("CH1 max <= 5.5 V\n", cx));
                    cx.run_until_parked();
                }
                cx.executor().advance_clock(std::time::Duration::from_millis(1500));
                cx.run_until_parked();
                assert_eq!(v.read_with(cx, |v, _| v.drafts.left()), [file.clone()], "{way}: a crash lets go of the only copy");
                // The window goes without a question, as when the power does.
                cx.update(|w, _| w.remove_window());
            }
            cx0.run_until_parked();
            if way != "later" {
                std::fs::write(&file, new).unwrap();
            }
            let (v, cx) = keeping(cx0, &drafts, &dir);
            if way == "later" {
                let (text, said) = typed_limits(&v, cx);
                assert!(text == "CH1 max <= 5 V\n" && said.contains("is back") && unsaved(&v, cx), "{text:?} {said}");
                std::fs::write(&file, new).unwrap();
                v.update(cx, |v, cx| v.look_at_captures(cx));
                cx.run_until_parked();
            }
            let (text, said) = typed_limits(&v, cx);
            if way == "typed" {
                assert!(text == "CH1 max <= 5.5 V\n" && said.contains("changed on disk") && unsaved(&v, cx), "{text:?} {said}");
            } else {
                assert!(text == new && !said.contains("is back"), "{way}: {text:?} {said}");
                assert_eq!((count(&v, cx, "FAIL"), count(&v, cx, "PASS"), unsaved(&v, cx)), (1, 4, false), "{way}");
                assert!(v.read_with(cx, |v, _| v.drafts.left().is_empty()), "{way}");
            }
            cx.update(|w, _| w.remove_window());
            let _ = std::fs::remove_dir_all(dir.parent().unwrap());
        }
    }

    /// Another program emptied limits.txt and then the app stopped. The kept list can be the only one, and the next start did not name it,
    /// because a file was there. It names it unless there is another list.
    #[gpui::test]
    fn a_kept_list_is_named_at_the_start_while_its_file_has_none(cx0: &mut gpui::TestAppContext) {
        let (old, new) = ("CH1 max <= 5 V\n", "CH1 max <= 3.6 V\n");
        for (n, (after, named)) in [(&b""[..], true), (&b"\xff"[..], true), (new.as_bytes(), false)].into_iter().enumerate() {
            let dir = five(&format!("emptied-{n}"), old);
            let drafts = dir.with_file_name("drafts-kept");
            let file = dir.join("limits.txt");
            {
                let (v, cx) = keeping(cx0, &drafts, &dir);
                std::fs::write(&file, "").unwrap();
                v.update(cx, |v, cx| v.look_at_captures(cx));
                cx.run_until_parked();
                cx.executor().advance_clock(std::time::Duration::from_millis(1500));
                cx.run_until_parked();
                assert_eq!(v.read_with(cx, |v, _| v.drafts.left()), [file.clone()]);
                // The window goes without a question, as when the power does.
                cx.update(|w, _| w.remove_window());
            }
            cx0.run_until_parked();
            std::fs::write(&file, after).unwrap();
            let (v, cx) = cx0.add_window_view(|window, cx| Volt::new(None, window, cx));
            v.update(cx, |v, cx| {
                v.drafts.dir = Some(drafts.clone());
                v.restore_left(cx);
            });
            let said = v.read_with(cx, |v, _| v.notice.clone().map(|n| n.0).unwrap_or_default());
            assert_eq!(said.contains("Not saved last time") && said.contains(&file.display().to_string()), named, "{n}: {said}");
            v.update(cx, |v, cx| v.open_captures(&dir, cx));
            cx.run_until_parked();
            assert_eq!(typed_limits(&v, cx).0, if named { old } else { new }, "{n}");
            cx.update(|w, _| w.remove_window());
            let _ = std::fs::remove_dir_all(dir.parent().unwrap());
        }
    }

    /// What is typed while the file is gone is the person's own, and a list that comes back does not go over it.
    #[gpui::test]
    fn limits_typed_while_the_file_is_gone_stay(cx: &mut gpui::TestAppContext) {
        let dir = five("typed-gone", "CH1 max <= 5 V\n");
        let file = dir.join("limits.txt");
        let (v, cx) = opened(cx, &dir);
        std::fs::remove_file(&file).unwrap();
        v.update(cx, |v, cx| v.look_at_captures(cx));
        cx.run_until_parked();
        let area = v.read_with(cx, |v, _| v.captures.as_ref().unwrap().limits.clone());
        area.update(cx, |a, cx| a.set_by_automation("CH1 max <= 5.5 V\n", cx));
        cx.run_until_parked();
        std::fs::write(&file, "CH1 max <= 3.6 V\n").unwrap();
        v.update(cx, |v, cx| v.look_at_captures(cx));
        cx.run_until_parked();
        assert_eq!((typed_limits(&v, cx).0.as_str(), unsaved(&v, cx)), ("CH1 max <= 5.5 V\n", true));
        assert_eq!(v.read_with(cx, |v, _| v.captures.as_ref().unwrap().message()).as_deref(), Some(NOT_THE_FILE));
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    /// A list that may be cut off is Not checked. It passed as soon as its file was gone, though nobody had said that it is whole.
    #[gpui::test]
    fn a_cut_off_list_stays_not_checked_when_its_file_goes(cx: &mut gpui::TestAppContext) {
        let dir = rails("open-gone");
        let file = dir.join("limits.txt");
        std::fs::write(&file, "3V3 max <= 3.6 V\n1V8 after 3V3").unwrap();
        let (v, cx) = opened(cx, &dir);
        assert_eq!(count(&v, cx, "PASS"), 0);
        std::fs::remove_file(&file).unwrap();
        v.update(cx, |v, cx| v.look_at_captures(cx));
        cx.run_until_parked();
        assert_eq!((count(&v, cx, "PASS"), unsaved(&v, cx)), (0, true));
        // Save says that the list is whole.
        v.update(cx, |v, cx| v.save_limits(cx));
        cx.run_until_parked();
        assert_eq!((count(&v, cx, "PASS"), unsaved(&v, cx), file.exists()), (2, false, true));
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    /// SN-1 was handed over, and then a report was saved with the corrected serial SN-2, which stands in setup.txt.
    #[gpui::test]
    fn a_corrected_serial_stays_when_the_folder_is_opened_again(cx: &mut gpui::TestAppContext) {
        let dir = folder("serial");
        let b = bench::bench(&dir, bench::limits(&bench::read_limits(&dir).unwrap()).unwrap()).unwrap();
        bench_out::hand_over(&b, &dir, &bench_out::UnitId { serial: Some("SN-1".into()), revision: Some("B".into()), ..Default::default() }).unwrap();
        std::fs::write(dir.join("setup.txt"), "Unit: SN-2\n").unwrap();
        let (v, cx) = opened(cx, &dir);
        let boxes = |v: &Entity<Volt>, cx: &mut gpui::VisualTestContext| v.read_with(cx, |v, cx| {
            let k = v.captures.as_ref().unwrap();
            (k.serial.read(cx).text().to_string(), k.revision.read(cx).text().to_string())
        });
        assert_eq!(boxes(&v, cx), ("SN-2".to_string(), "B".to_string()));
        let said = typed_limits(&v, cx).1;
        assert!(said.contains("SN-1") && said.contains("SN-2"), "{said}");
        // Without a serial in setup.txt a retest keeps the one of its handover.
        std::fs::remove_file(dir.join("setup.txt")).unwrap();
        v.update(cx, |v, cx| v.open_captures(&dir, cx));
        cx.run_until_parked();
        assert_eq!(boxes(&v, cx).0, "SN-1");
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    /// setup.txt says SN-1, SN-2 is typed and only handed over. The old serial came back into the box, and the next report was
    /// for the wrong board. The folder of the boards that the person of this computer handed over last is put back at the end.
    #[gpui::test]
    fn a_serial_that_was_only_handed_over_stays(cx: &mut gpui::TestAppContext) {
        let dir = folder("only-handed");
        std::fs::write(dir.join("setup.txt"), "Operator: A. Tester\nUnit: SN-1\n").unwrap();
        let _alone = BOARDS.lock().unwrap_or_else(|e| e.into_inner());
        let memory = quarter_link::cards_dir().map(|c| quarter_link::handover::boards_memory(&c));
        let before = memory.as_ref().and_then(|f| std::fs::read(f).ok());
        let (v, cx) = opened(cx, &dir);
        let serial = v.read_with(cx, |v, _| v.captures.as_ref().unwrap().serial.clone());
        serial.update(cx, |i, cx| i.set("SN-2", cx));
        // The revision is kept by the handover, and is asked about until then.
        let revision = v.read_with(cx, |v, _| v.captures.as_ref().unwrap().revision.clone());
        revision.update(cx, |i, cx| i.set("B", cx));
        let asked = |cx: &mut gpui::VisualTestContext| v.read_with(cx, |v, cx| v.close_question(cx));
        assert!(asked(cx).is_some_and(|q| q.contains("revision")));
        v.update(cx, |v, cx| v.hand_over_captures(cx));
        cx.run_until_parked();
        assert_eq!(asked(cx), None);
        if let Some(f) = memory {
            let _ = match before { Some(was) => std::fs::write(f, was), None => std::fs::remove_file(f) };
        }
        assert_eq!(std::fs::read_to_string(dir.join("setup.txt")).unwrap(), "Operator: A. Tester\nUnit: SN-2\n");
        let r = quarter_link::handover::read(&quarter_link::handover::place(&dir, "measured")).unwrap();
        assert_eq!((r.handover.serial.as_deref(), r.state), (Some("SN-2"), quarter_link::handover::State::Fresh));
        v.update(cx, |v, cx| v.open_captures(&dir, cx));
        cx.run_until_parked();
        let now = v.read_with(cx, |v, cx| v.captures.as_ref().unwrap().serial.read(cx).text().to_string());
        assert_eq!((now.as_str(), typed_limits(&v, cx).1.as_str()), ("SN-2", ""), "one serial, and nothing to ask");
        assert_eq!((v.read_with(cx, |v, cx| v.captures.as_ref().unwrap().board(cx)[1].clone()).as_str(), asked(cx)), ("B", None));
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    /// The serial and the operator were corrected in an editor beside the open folder. Hand over put the old ones back without a word, and
    /// the handover was for the wrong board.
    #[gpui::test]
    fn a_setup_file_corrected_beside_the_window_is_not_written_over(cx: &mut gpui::TestAppContext) {
        let dir = folder("setup-since");
        let file = dir.join("setup.txt");
        std::fs::write(&file, "Operator: A. Tester\nUnit: SN-1\n").unwrap();
        let (v, cx) = opened(cx, &dir);
        let boxes = |cx: &mut gpui::VisualTestContext| v.read_with(cx, |v, cx| v.captures.as_ref().unwrap().three(cx));
        let of = |operator: &str, unit: &str| bench::Setup { operator: operator.into(), unit: unit.into(), ..Default::default() };
        let corrected = "Operator: B. Tester\nUnit: SN-2\n";
        std::fs::write(&file, corrected).unwrap();
        v.update(cx, |v, cx| v.hand_over_captures(cx));
        cx.run_until_parked();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), corrected);
        assert!(!quarter_link::handover::place(&dir, "measured").exists(), "it was handed over for the old serial");
        assert_eq!((boxes(cx), typed_limits(&v, cx).1.as_str()), (of("B. Tester", "SN-2"), SETUP_CHANGED));
        // Save report writes the file too. What is typed stays, and the other box follows.
        let serial = v.read_with(cx, |v, _| v.captures.as_ref().unwrap().serial.clone());
        serial.update(cx, |i, cx| i.set("SN-7", cx));
        let again = "Operator: C. Tester\nUnit: SN-3\n";
        std::fs::write(&file, again).unwrap();
        v.update(cx, |v, cx| v.write_captures(As::Page, cx));
        cx.run_until_parked();
        assert!(!cx.did_prompt_for_new_path() && std::fs::read_to_string(&file).unwrap() == again);
        assert_eq!((boxes(cx), typed_limits(&v, cx).1.as_str()), (of("C. Tester", "SN-7"), SETUP_CHANGED));
        // The person was told, so the boxes are written now.
        v.update(cx, |v, cx| v.write_captures(As::Page, cx));
        cx.run_until_parked();
        assert!(cx.did_prompt_for_new_path(), "{}", typed_limits(&v, cx).1);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "Operator: C. Tester\nUnit: SN-7\n");
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    /// The equipment, the operator and the company were typed and the page was left before a report: they were gone without a question,
    /// and the company did not come back after a report either.
    #[gpui::test]
    fn what_is_typed_in_the_boxes_is_asked_about_and_comes_back(cx: &mut gpui::TestAppContext) {
        let dir = folder("boxes-typed");
        let (v, cx) = opened(cx, &dir);
        let asked = |cx: &mut gpui::VisualTestContext| v.read_with(cx, |v, cx| v.close_question(cx));
        let set = |cx: &mut gpui::VisualTestContext, operator: &str, company: &str| {
            let (o, c) = v.read_with(cx, |v, _| { let k = v.captures.as_ref().unwrap(); (k.operator.clone(), k.company.clone()) });
            o.update(cx, |i, cx| i.set(operator, cx));
            c.update(cx, |i, cx| i.set(company, cx));
        };
        let file = dir.join("setup.txt");
        assert_eq!(asked(cx), None);
        // Don't save writes nothing, and the same text is not asked about again.
        set(cx, "A. Tester", "Ada Ltd");
        assert_eq!(asked(cx).as_deref(), Some("the equipment, operator, serial or company"));
        v.update(cx, |v, cx| v.left_by(1, |_, _| {}, cx));
        assert!(asked(cx).is_none() && !file.exists());
        // Save keeps them, and the limits stay as they are.
        set(cx, "B. Tester", "Ada Ltd");
        let list = std::fs::read_to_string(dir.join("limits.txt")).unwrap();
        v.update(cx, |v, cx| v.left_by(0, |_, _| {}, cx));
        assert_eq!((asked(cx), std::fs::read_to_string(dir.join("limits.txt")).unwrap()), (None, list));
        let kept = std::fs::read_to_string(&file).unwrap();
        assert!(kept.contains("Operator: B. Tester\n") && kept.ends_with("Company: Ada Ltd\n"), "{kept}");
        v.update(cx, |v, cx| v.open_captures(&dir, cx));
        cx.run_until_parked();
        let back = v.read_with(cx, |v, cx| v.captures.as_ref().unwrap().boxes(cx));
        assert_eq!((back.0.operator.as_str(), back.1.as_str(), asked(cx)), ("B. Tester", "Ada Ltd", None));
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    /// The company was changed in an editor beside the open folder. The report named the old one without a word, and a company that was
    /// typed meanwhile could never be saved.
    #[gpui::test]
    fn a_company_changed_beside_the_window_is_not_reported_as_the_old_one(cx: &mut gpui::TestAppContext) {
        let dir = folder("company-since");
        let file = dir.join("setup.txt");
        std::fs::write(&file, "Company: Ada Ltd\n").unwrap();
        let (v, cx) = opened(cx, &dir);
        let company = v.read_with(cx, |v, _| v.captures.as_ref().unwrap().company.clone());
        let text = |cx: &mut gpui::VisualTestContext| company.read_with(cx, |i, _| i.text().to_string());
        assert_eq!(text(cx), "Ada Ltd");
        std::fs::write(&file, "Company: Bob Ltd\n").unwrap();
        v.update(cx, |v, cx| v.write_captures(As::Page, cx));
        cx.run_until_parked();
        assert!(!cx.did_prompt_for_new_path());
        assert_eq!((text(cx).as_str(), typed_limits(&v, cx).1.as_str()), ("Bob Ltd", SETUP_CHANGED));
        // What is typed stays. The first Save says that the file changed, and the second one writes.
        company.update(cx, |i, cx| i.set("Cy Ltd", cx));
        std::fs::write(&file, "Company: Dan Ltd\n").unwrap();
        for (said, kept) in [(SETUP_CHANGED, "Company: Dan Ltd\n"), ("Saved to", "Company: Cy Ltd\n")] {
            v.update(cx, |v, cx| v.save_limits(cx));
            assert!(typed_limits(&v, cx).1.starts_with(said), "{}", typed_limits(&v, cx).1);
            assert_eq!((text(cx).as_str(), std::fs::read_to_string(&file).unwrap().as_str()), ("Cy Ltd", kept));
        }
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    /// Save after Don't save wrote no box and said that it had saved. Save has no file for the revision, and says what keeps it.
    #[gpui::test]
    fn a_save_that_is_pressed_after_dont_save_writes_and_says_what_it_cannot_keep(cx: &mut gpui::TestAppContext) {
        let dir = folder("let-go-saved");
        let (v, cx) = opened(cx, &dir);
        let (area, operator, revision) = v.read_with(cx, |v, _| { let k = v.captures.as_ref().unwrap(); (k.limits.clone(), k.operator.clone(), k.revision.clone()) });
        let list = "CH1 max <= 9 V\n";
        area.update(cx, |a, cx| a.set_by_automation(list, cx));
        operator.update(cx, |i, cx| i.set("A. Tester", cx));
        v.update(cx, |v, cx| v.left_by(1, |_, _| {}, cx));
        assert!(v.read_with(cx, |v, cx| v.close_question(cx)).is_none() && !dir.join("setup.txt").exists());
        v.update(cx, |v, cx| v.save_limits(cx));
        assert!(std::fs::read_to_string(dir.join("setup.txt")).unwrap().contains("Operator: A. Tester\n"));
        assert_eq!(std::fs::read_to_string(dir.join("limits.txt")).unwrap(), list);
        revision.update(cx, |i, cx| i.set("B", cx));
        v.update(cx, |v, cx| v.left_by(0, |_, _| panic!("the page was left"), cx));
        assert_eq!(typed_limits(&v, cx).1, HAND_OVER_KEEPS);
        assert!(v.read_with(cx, |v, cx| v.close_question(cx)).is_some_and(|q| q.contains("Hand over")));
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    /// The boxes can be typed in while the captures are read. Stop took the page away and only the limits came back.
    #[gpui::test]
    fn boxes_typed_while_the_captures_are_read_outlive_a_stop(cx0: &mut gpui::TestAppContext) {
        let dir = folder("boxes-stop");
        let drafts = dir.with_file_name("drafts-kept");
        std::fs::write(dir.join("setup.txt"), "Operator: A. Tester\nUnit: SN-1\n").unwrap();
        cx0.update(|cx| quarter_kit::settings::init("Voltage", &[], cx));
        let (v, cx) = cx0.add_window_view(|window, cx| Volt::new(None, window, cx));
        v.update(cx, |v, cx| {
            v.drafts.dir = Some(drafts.clone());
            v.open_captures(&dir, cx);
            let k = v.captures.as_ref().unwrap();
            for (i, text) in [(&k.operator, "B. Tester"), (&k.company, "Ada Ltd"), (&k.revision, "B")] {
                i.update(cx, |i, cx| i.set(text, cx));
            }
            v.stop_reading(cx);
        });
        cx.run_until_parked();
        assert!(v.read_with(cx, |v, _| v.captures.is_none()));
        v.update(cx, |v, cx| v.open_captures(&dir, cx));
        cx.run_until_parked();
        let (boxes, board) = v.read_with(cx, |v, cx| { let k = v.captures.as_ref().unwrap(); (k.boxes(cx), k.board(cx)) });
        assert_eq!((boxes.0.operator.as_str(), boxes.0.unit.as_str(), boxes.1.as_str(), board[1].as_str()), ("B. Tester", "SN-1", "Ada Ltd", "B"));
        let said = typed_limits(&v, cx).1;
        assert!(said.contains("is back") && !said.contains("changed on disk"), "{said}");
        assert!(v.read_with(cx, |v, cx| v.close_question(cx)).is_some());
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    /// setup.txt was locked while the folder was opened, so the boxes were blank, and Hand over emptied its lines. Here it comes between
    /// the two readings.
    #[gpui::test]
    fn a_setup_file_that_was_held_at_the_start_comes_into_the_boxes(cx: &mut gpui::TestAppContext) {
        let dir = folder("setup-held");
        let (v, cx) = opened(cx, &dir);
        v.update(cx, |v, cx| {
            v.open_captures(&dir, cx);
            std::fs::write(dir.join("setup.txt"), "Operator: A. Tester\nUnit: SN-1\n").unwrap();
        });
        cx.run_until_parked();
        let boxes = v.read_with(cx, |v, cx| v.captures.as_ref().unwrap().three(cx));
        assert_eq!((boxes.operator.as_str(), boxes.unit.as_str()), ("A. Tester", "SN-1"));
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    /// One look of the clock at limits.txt. What calls it is one line beside the look at the files of a drawing.
    fn look(v: &Entity<Volt>, cx: &mut gpui::VisualTestContext) {
        v.update(cx, |v, cx| v.look_at_list(cx));
        cx.run_until_parked();
    }

    /// An editor beside the app tightens the limits and the window is never left. Driven: the clock itself.
    #[gpui::test]
    fn the_clock_reads_the_limits_again(cx: &mut gpui::TestAppContext) {
        let dir = five("clock", "CH1 max <= 5 V\n");
        let (v, cx) = opened(cx, &dir);
        cx.update(|w, _| w.activate_window());
        cx.run_until_parked();
        assert_eq!(count(&v, cx, "PASS"), 5);
        std::fs::write(dir.join("limits.txt"), "CH1 max <= 3.6 V\n").unwrap();
        for _ in 0..2 {
            cx.executor().advance_clock(quarter_kit::inputs::EVERY);
            cx.run_until_parked();
        }
        assert_eq!((count(&v, cx, "FAIL"), count(&v, cx, "PASS")), (1, 4));
        assert_eq!(typed_limits(&v, cx).0, "CH1 max <= 3.6 V\n");
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    /// A program writes the list in two parts, and the first part passes. While it writes, no PASS is on the page, and the first
    /// part never comes into the box. Nothing is said before there is something to say.
    #[gpui::test]
    fn a_half_written_list_gives_no_pass_and_is_not_read(cx: &mut gpui::TestAppContext) {
        let dir = five("two-parts", "CH1 max <= 5 V\n");
        let file = dir.join("limits.txt");
        let (v, cx) = opened(cx, &dir);
        let under = |cx: &mut gpui::VisualTestContext| v.read_with(cx, |v, _| v.captures.as_ref().unwrap().message());
        look(&v, cx);
        assert_eq!((count(&v, cx, "PASS"), under(cx)), (5, None), "nothing changed");
        for part in ["CH1 max <= 5.5 V\n", "CH1 max <= 5.5 V\nCH1 min >= -1 V\nCH1 max <= 3.6 V\n"] {
            std::fs::write(&file, part).unwrap();
            look(&v, cx);
            assert_eq!((count(&v, cx, "PASS"), under(cx).as_deref()), (0, Some(BEING_WRITTEN)));
            assert_eq!(typed_limits(&v, cx), ("CH1 max <= 5 V\n".to_string(), String::new()));
        }
        look(&v, cx);
        assert_eq!((count(&v, cx, "FAIL"), count(&v, cx, "PASS"), under(cx)), (1, 14, None));
        assert!(typed_limits(&v, cx).1.contains(LIST_CHANGED));
        // It is taken away and put back as it was: the results stand again.
        let whole = std::fs::read(&file).unwrap();
        let away = dir.join("away.txt");
        std::fs::rename(&file, &away).unwrap();
        look(&v, cx);
        assert_eq!(count(&v, cx, "PASS"), 0);
        std::fs::rename(&away, &file).unwrap();
        look(&v, cx);
        look(&v, cx);
        assert_eq!((count(&v, cx, "PASS"), std::fs::read(&file).unwrap()), (14, whole));
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    /// What is typed is held while the file changes beside it: the results are of the box, and are not taken away.
    #[gpui::test]
    fn typed_limits_are_held_while_the_file_changes(cx: &mut gpui::TestAppContext) {
        let dir = five("typed-clock", "CH1 max <= 5 V\n");
        let (v, cx) = opened(cx, &dir);
        let typed = "CH1 max <= 5.5 V\n";
        let area = v.read_with(cx, |v, _| v.captures.as_ref().unwrap().limits.clone());
        area.update(cx, |a, cx| a.set_by_automation(typed, cx));
        cx.run_until_parked();
        std::fs::write(dir.join("limits.txt"), "CH1 max <= 3.6 V\n").unwrap();
        look(&v, cx);
        assert_eq!(count(&v, cx, "PASS"), 5);
        look(&v, cx);
        let under = v.read_with(cx, |v, _| v.captures.as_ref().unwrap().message());
        assert_eq!((typed_limits(&v, cx).0.as_str(), count(&v, cx, "PASS"), under.as_deref()), (typed, 5, Some(NOT_THE_FILE)));
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    /// limits.txt cannot be opened for a while, as when a sync program holds it. A folder of that name stands for it here. Each
    /// look tries again, the reason is said once, and the results come back without a click.
    #[gpui::test]
    fn a_list_that_is_held_for_a_moment_is_tried_again(cx: &mut gpui::TestAppContext) {
        let list = "CH1 max <= 5 V\n";
        let dir = five("held", list);
        let (file, away) = (dir.join("limits.txt"), dir.with_file_name("limits-away"));
        let (v, cx) = opened(cx, &dir);
        v.update(cx, |v, _| v.captures.as_mut().unwrap().handed = Some("Handed over as SN-1: 5 rows, 0 not checked.".into()));
        std::fs::rename(&file, &away).unwrap();
        std::fs::create_dir(&file).unwrap();
        look(&v, cx);
        look(&v, cx);
        assert!(count(&v, cx, "PASS") == 0 && typed_limits(&v, cx).1.ends_with(UNTIL_READ), "{}", typed_limits(&v, cx).1);
        // The person puts the message away: it does not come back with each look.
        v.update(cx, |v, _| v.notice = None);
        look(&v, cx);
        assert_eq!((typed_limits(&v, cx), count(&v, cx, "PASS")), ((list.to_string(), String::new()), 0));
        // Free again, with the look at the time and the size out of the way: only the next try can find it.
        std::fs::remove_dir(&file).unwrap();
        std::fs::rename(&away, &file).unwrap();
        v.update(cx, |v, _| v.captures.as_mut().unwrap().list = Inputs::of([&file]));
        look(&v, cx);
        assert_eq!((count(&v, cx, "PASS"), unsaved(&v, cx)), (5, false));
        let handed = v.read_with(cx, |v, _| v.captures.as_ref().unwrap().handed.clone().unwrap());
        assert!(!handed.ends_with(OLD_HANDOVER), "the list is the same one: {handed}");
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    /// The same when the folder is opened while the list is held: it comes into the empty box by itself.
    #[gpui::test]
    fn a_list_that_was_held_at_the_start_comes_into_the_box(cx: &mut gpui::TestAppContext) {
        let dir = five("held-first", "");
        let file = dir.join("limits.txt");
        std::fs::remove_file(&file).unwrap();
        std::fs::create_dir(&file).unwrap();
        let (v, cx) = opened(cx, &dir);
        assert!(held(&v, cx).0.is_empty());
        std::fs::remove_dir(&file).unwrap();
        std::fs::write(&file, "CH1 max <= 3.6 V\n").unwrap();
        v.update(cx, |v, _| v.captures.as_mut().unwrap().list = Inputs::of([&file]));
        look(&v, cx);
        assert_eq!((count(&v, cx, "FAIL"), count(&v, cx, "PASS"), typed_limits(&v, cx).0.as_str()), (1, 4, "CH1 max <= 3.6 V\n"));
        // One that is no text is not read again until somebody changes it.
        std::fs::write(&file, [0xff, 0xfe, 0x43, 0x00]).unwrap();
        look(&v, cx);
        look(&v, cx);
        let k = v.read_with(cx, |v, _| { let k = v.captures.as_ref().unwrap(); (k.again, k.closed.is_some()) });
        assert_eq!((k, count(&v, cx, "PASS")), ((false, true), 0));
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    /// Our own Save is no change of another program: the results stay, and nothing is said of it.
    #[gpui::test]
    fn a_save_of_our_own_is_no_change_on_disk(cx: &mut gpui::TestAppContext) {
        let dir = five("own-save", "CH1 max <= 5 V\n");
        let (v, cx) = opened(cx, &dir);
        let area = v.read_with(cx, |v, _| v.captures.as_ref().unwrap().limits.clone());
        area.update(cx, |a, cx| a.set_by_automation("CH1 max <= 5.25 V\n", cx));
        cx.run_until_parked();
        v.update(cx, |v, cx| v.save_limits(cx));
        for _ in 0..2 {
            look(&v, cx);
            assert_eq!((count(&v, cx, "PASS"), unsaved(&v, cx)), (5, false));
            assert!(!typed_limits(&v, cx).1.contains(LIST_CHANGED));
        }
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    /// The captures of `five` go between 0 and 3.3 V and do not say where the range of the scope ends: each PASS has the line on
    /// what to look at, and the row is high enough for it.
    #[gpui::test]
    fn a_pass_on_a_flat_top_has_the_line_in_its_row(cx: &mut gpui::TestAppContext) {
        let dir = five("flat-top", "CH1 max <= 3.6 V\nCH1 max >= 3 V\n");
        let (v, cx) = opened(cx, &dir);
        let lines = v.read_with(cx, |v, _| {
            let b = v.captures.as_ref().unwrap().bench.clone().unwrap();
            b.verdicts.iter().map(|x| (b.limits.all[x.limit].most.is_some(), x.answer.word(), bench_out::look_at(&b, x).is_some())).collect::<Vec<_>>()
        });
        assert_eq!(lines.iter().filter(|l| **l == (true, "PASS", true)).count(), 4, "{lines:?}");
        assert!(lines.iter().filter(|l| !l.0 || l.1 == "FAIL").all(|l| !l.2), "{lines:?}");
        // The page: 0 is the FAIL, 1 to 4 pass with the line, and the rest hold whatever was cut off.
        let high = |cx: &mut gpui::VisualTestContext, name: &'static str| f32::from(cx.debug_bounds(name).expect("the row is laid out").size.height);
        let (with, without) = (high(cx, "verdict 1"), high(cx, "verdict 6"));
        assert!(with > without + 10., "{with} and {without}");
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }
}

#[cfg(test)]
impl Captures {
    /// The names of the files on the page, once they are read.
    pub fn files(&self) -> Vec<String> {
        self.bench.iter().flat_map(|b| b.files.iter().map(|f| f.name.clone())).collect()
    }

    /// The channel whose curve is on show.
    pub fn on_show(&self) -> Option<String> {
        Some(self.bench.as_ref()?.rows.get(self.picked?)?.channel.clone())
    }
}
