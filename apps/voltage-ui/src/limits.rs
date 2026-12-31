//! Limits on the simulation, in the window: a box of limit lines beside the drawing (kept as `NAME.limits.txt`), held
//! after every run, and a scope capture laid over a simulated curve with its band.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use gpui::{AnyElement, Context, Entity, FontWeight, PathPromptOptions, SharedString, div, prelude::*, px};
use quarter_kit::FollowsFocus;
use quarter_kit::area::{Area, AreaEvent, Tongue};
use quarter_kit::chart::Curve;
use quarter_kit::input::{Input, InputEvent};
use quarter_kit::inputs::{self, Inputs, Look, Moved};
use quarter_kit::{Kind, button, c, icon_button, small_title};
use quarter_report::limits::{Answer as Held, Verdict};
use quarter_schematic::{Item, Sheet};
use voltage::against::{self, Band, Tolerance};
use voltage::sim_check;
use voltage::work::Answer;

use crate::sim_out::Compared;
use crate::state::{Below, CAPTURE_HELP, CUT, Front, Volt};

/// What the limits box says before anything is typed.
const HINT: &str = "One limit on each line, such as\nV(out) max <= 3.6 V\nV(out) rise time <= 2 ms\nt63 value 0.9..1.1 ms";

/// What one file on the disk still has to do before an answer is of it.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Wait {
    #[default]
    Nothing,
    /// Somebody is writing it.
    Moving,
    /// Nobody writes it any more: it is read as soon as the drawing is in front.
    Read,
    /// It could not be opened, as when Excel, a sync or a virus scanner holds it for a moment: tried again at the next look.
    Again,
}

/// One file on the disk that the answer of a drawing rests on.
#[derive(Default)]
pub struct Watched {
    inputs: Inputs,
    /// Why no answer holds for what is on the disk now.
    pub said: Option<String>,
    wait: Wait,
    /// It changed since it was looked into last, so what is said of it now is news.
    news: bool,
}

impl Watched {
    /// Right before the file is read, and right after this window wrote it.
    pub(crate) fn of(path: &Path) -> Watched {
        Watched { inputs: Inputs::of([path]), ..Watched::default() }
    }

    /// One look at the file. `now`: without waiting for a second one.
    fn look(&mut self, now: bool) {
        let look = if now { self.inputs.look_now() } else { self.inputs.look() };
        self.note(look);
    }

    /// Takes in one look at the file.
    fn note(&mut self, look: Look) {
        let (wait, moved) = match look {
            Look::Same => return,
            Look::Moving(v) => (Wait::Moving, v),
            Look::Settled(v) => (Wait::Read, v),
        };
        self.wait = wait;
        // Empty: the file is as it was at first again. What was said stands until it was read.
        if !moved.is_empty() {
            self.said = Some(inputs::say(&moved));
        }
    }

    /// Whether it is to be read now. It is asked once.
    fn take_due(&mut self) -> bool {
        let due = matches!(self.wait, Wait::Read | Wait::Again);
        if due {
            (self.news, self.wait) = (self.wait == Wait::Read, Wait::Nothing);
        }
        due
    }

    /// It was not read. `shut`: it could not even be opened, so it is tried again at the next look. One that was opened waits
    /// until it changes. True when the person has not heard this yet.
    fn refuse(&mut self, why: String, shut: bool) -> bool {
        let new = std::mem::take(&mut self.news) || self.said.as_ref() != Some(&why);
        (self.said, self.wait) = (Some(why), if shut { Wait::Again } else { Wait::Nothing });
        new
    }

    /// Why the file could not be opened: nothing holds until it was read, and it is tried again at the next look.
    pub(crate) fn shut(&mut self, why: String) {
        self.refuse(why, true);
    }
}

/// The model files that the run read by `.include` and `.lib`. They are known only when the run is done.
#[derive(Default)]
pub struct Models {
    watched: Watched,
    files: Vec<PathBuf>,
}

impl Models {
    /// After a run, away from the window. `read`: the files that it read, with the SHA-256 of what it read. `known`: those of
    /// the run before. When the run has a fault, one of them that is gone or cannot be opened may be what it did not find, so
    /// it is looked for too.
    pub(crate) fn of(read: &[(PathBuf, String)], known: Vec<PathBuf>, faulty: bool) -> Models {
        let mut files: Vec<PathBuf> = read.iter().map(|r| r.0.clone()).collect();
        if faulty {
            files.extend(known.into_iter().filter(|k| read.iter().all(|r| r.0 != *k) && std::fs::File::open(k).is_err()));
        }
        // Taken before they are held against what the run read: a later change is seen by the next look.
        let mut watched = Watched { inputs: Inputs::of(&files), ..Watched::default() };
        let moved: Vec<(PathBuf, Moved)> = read.iter().filter_map(|(f, sum)| match quarter_report::sha256_file(f) {
            Ok(now) => (now != *sum).then(|| (f.clone(), Moved::Changed)),
            Err(e) => (e.kind() == ErrorKind::NotFound).then(|| (f.clone(), Moved::Gone)),
        }).collect();
        if let Err(why) = can_be_opened(&files) {
            watched.shut(why);
        } else if !moved.is_empty() {
            watched.note(Look::Settled(moved));
        }
        Models { watched, files }
    }

    /// Of a drawing that was saved in another folder. Nothing passes until the run there brings its own.
    pub(crate) fn elsewhere() -> Models {
        let said = "The drawing is in another folder now, and its model files are read there.".to_string();
        Models { watched: Watched { said: Some(said), ..Watched::default() }, files: vec![] }
    }

    pub(crate) fn files(&self) -> Vec<PathBuf> {
        self.files.clone()
    }
}

/// Whether a drawing has a command that reads a file beside it: `.include`, `.inc` or `.lib`.
pub(crate) fn names_files(s: &Sheet) -> bool {
    s.items.iter().any(|i| match i {
        Item::Text { text, command: true, .. } => {
            let t = text.to_ascii_lowercase();
            t.contains(".inc") || t.contains(".lib")
        }
        _ => false,
    })
}

/// The files that the answer of the drawing in front rests on. Each has its own look, so that what the window writes itself
/// is taken in without letting go of a change in another one.
#[derive(Default)]
pub struct Behind {
    pub drawing: Watched,
    pub limits: Watched,
    pub models: Models,
}

impl Behind {
    pub(crate) fn of(drawing: &Path) -> Behind {
        Behind { drawing: Watched::of(drawing), limits: Watched::of(&sim_check::beside(drawing)), models: Models::default() }
    }

    /// Why the curves and the numbers are not of what is on the disk: the drawing or its models changed.
    pub(crate) fn answer_said(&self) -> Option<String> {
        together([&self.drawing.said, &self.models.watched.said])
    }

    /// The files as they are at the last look, for one more look after a dialog. `limits`: with the limits file.
    pub(crate) fn as_seen(&self, limits: bool) -> Vec<Inputs> {
        [Some(&self.drawing), Some(&self.models.watched), limits.then_some(&self.limits)].into_iter().flatten().map(|w| w.inputs.clone()).collect()
    }

    /// What changed on the disk and is not read in, in words.
    pub(crate) fn said(&self) -> Option<String> {
        together([&self.drawing.said, &self.limits.said, &self.models.watched.said])
    }

    /// Something is to be read, and nothing is being written: a half written file is not held against the other one.
    fn ready(&self) -> bool {
        let all = [self.drawing.wait, self.limits.wait, self.models.watched.wait];
        all.iter().any(|w| matches!(w, Wait::Read | Wait::Again)) && !all.contains(&Wait::Moving)
    }
}

fn together<const N: usize>(said: [&Option<String>; N]) -> Option<String> {
    let all: Vec<&str> = said.into_iter().filter_map(|w| w.as_deref()).collect();
    (!all.is_empty()).then(|| all.join(" "))
}

/// What changed since the files were seen, in words, or None. For the moment between the dialog that asks for a name and the
/// writing: another program can have written them while the dialog was open.
pub(crate) fn moved_since(seen: &mut [Inputs]) -> Option<String> {
    let moved: Vec<(PathBuf, Moved)> = seen.iter_mut().flat_map(|i| match i.look_now() {
        Look::Same => vec![],
        Look::Moving(v) | Look::Settled(v) => v,
    }).collect();
    (!moved.is_empty()).then(|| inputs::say(&moved))
}

/// What is done with a file that changed and that nobody writes any more.
#[derive(Debug, PartialEq)]
enum Then<T> {
    /// It holds what was read: what is on the screen holds again.
    Same,
    Read(T),
    /// It is not read, so nothing passes. Why.
    Not(String),
}

/// `disk`: the drawing as it is now and whether it looks cut off, None when it is not there. `saved`: the drawing as it was
/// read or written last, and `cut` whether that looked cut off. `all_saved`: nothing in the window is unsaved.
fn settled_drawing(name: &str, disk: Result<Option<(Sheet, bool)>, String>, saved: &Sheet, cut: bool, all_saved: bool) -> Then<()> {
    match disk {
        Err(why) => Then::Not(unread(name, &why)),
        Ok(None) => Then::Not(format!("{name} is no longer there.")),
        Ok(Some((sheet, short))) if sheet == *saved && short == cut => Then::Same,
        Ok(Some(_)) if all_saved => Then::Read(()),
        Ok(Some(_)) => Then::Not(format!("{name} changed on disk. What you have not saved stays, so it was not read. Open it again to read it.")),
    }
}

/// `disk`: the text of the limits file, None when it is not there. `was`: as it was read or written last. `typed`: what the
/// box holds. `other`: a Save found other limits in the file than were read.
fn settled_limits(name: &str, disk: Result<Option<String>, String>, was: Option<&str>, typed: &str, other: bool) -> Then<String> {
    let plain = |t: &str| t.replace("\r\n", "\n");
    let unsaved = match was {
        Some(w) => plain(w) != typed,
        None => !typed.trim().is_empty(),
    };
    match disk {
        Err(why) => Then::Not(unread(name, &why)),
        // With something in the box this is the only copy of it: that is said, and never passed over.
        Ok(None) if !other && typed.trim().is_empty() && was.is_none_or(|w| w.trim().is_empty()) => Then::Same,
        Ok(None) => Then::Not(format!("{name} is no longer there.")),
        Ok(Some(now)) if !other && was.is_some_and(|w| plain(w) == plain(&now)) => Then::Same,
        Ok(Some(now)) if !unsaved || plain(&now) == typed => Then::Read(now),
        Ok(Some(_)) => Then::Not(format!("{name} changed on disk. What you typed is not saved, so it was not read. Open the drawing again to read it.")),
    }
}

/// What the box is held against. `was`: the limits file as it was read or written last, None since it went. `last`: as it was when
/// it went. A box that still holds that text was not typed in, so a file that comes back is a change like any other.
fn known<'a>(was: Option<&'a str>, last: Option<&'a str>, typed: &str) -> Option<&'a str> {
    was.or(last.filter(|l| l.replace("\r\n", "\n") == typed))
}

pub(crate) fn name_of(f: &Path) -> String {
    f.file_name().map_or_else(|| f.display().to_string(), |n| n.to_string_lossy().into_owned())
}

fn unread(name: &str, why: &str) -> String {
    format!("Could not read {name}: {why}.")
}

/// Why a file was not read.
#[derive(Debug, PartialEq)]
enum Unread {
    /// It could not be opened. That may last a moment only.
    Shut(String),
    /// It was read, and it is not what it should be. It is read again when it changes.
    Bad(String),
}

impl Unread {
    fn is_shut(&self) -> bool {
        matches!(self, Unread::Shut(_))
    }

    fn why(self) -> String {
        match self {
            Unread::Shut(why) | Unread::Bad(why) => why,
        }
    }
}

pub(crate) fn is_gone(f: &Path) -> bool {
    std::fs::metadata(f).is_err_and(|e| e.kind() == ErrorKind::NotFound)
}

/// Why one of these files cannot be opened now. One that is gone is no reason to wait: the run names it.
fn can_be_opened(files: &[PathBuf]) -> Result<(), String> {
    files.iter().find_map(|f| std::fs::File::open(f).err().filter(|e| e.kind() != ErrorKind::NotFound).map(|e| unread(&name_of(f), &e.to_string()))).map_or(Ok(()), Err)
}

/// The drawing as it is on the disk now, and whether it looks cut off. None: it is not there.
fn sheet_on_disk(f: &Path) -> Result<Option<(Sheet, bool)>, Unread> {
    if is_gone(f) {
        return Ok(None);
    }
    let bytes = quarter_kit::disk::read_whole(f, quarter_kit::disk::LARGEST_SHEET).map_err(Unread::Shut)?;
    Ok(Some((Sheet::open(&name_of(f), &bytes).map_err(Unread::Bad)?, voltage::work::cut_off_in(&name_of(f), &bytes).is_some())))
}

/// A capture from its file, and whether its end may be missing.
fn capture_on_disk(f: &Path) -> Result<voltage::scope::Capture, Unread> {
    capture_of(quarter_report::read_file(f, voltage::csv::LARGEST_CAPTURE))
}

/// The same of what one reading of the file gave. That reading itself says whether the file was shut: asked a moment later it can
/// be free again.
fn capture_of(read: std::io::Result<Vec<u8>>) -> Result<voltage::scope::Capture, Unread> {
    let bytes = read.map_err(|e| match e.kind() {
        // Too large. Another try finds the same.
        ErrorKind::InvalidData => Unread::Bad(e.to_string()),
        _ => Unread::Shut(e.to_string()),
    })?;
    let (mut k, _) = voltage::scope::read_table_text(&String::from_utf8_lossy(&bytes)).map_err(|e| Unread::Bad(e.message))?;
    // Without its last line break the file may be cut off, as the command says too.
    k.whole = k.whole && voltage::work::cut_off(&bytes).is_none();
    Ok(k)
}

/// The text of a limits file as it is on the disk now. None: it is not there.
fn text_on_disk(f: &Path) -> Result<Option<String>, String> {
    match std::fs::read(f) {
        Ok(b) => Ok(Some(String::from_utf8_lossy(&b).into_owned())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

pub struct Limits {
    pub text: Entity<Area>,
    /// As the file beside the drawing was when it was read or written: a file that someone else changed since is not
    /// written over.
    pub was: Option<String>,
    /// As the file was when it went. While the box still holds it, nobody typed since. See [`known`].
    last: Option<String>,
    /// The file beside the drawing holds other limits than were read here: nothing says that those hold.
    pub other: bool,
    pub verdicts: Vec<Verdict>,
    pub bad: Vec<(usize, String)>,
    /// How many limits were held, those of the box and those written in the drawing.
    pub count: usize,
    pub in_drawing: usize,
    /// Limits written in the drawing that cannot be read: the line and the reason.
    pub unread_in_drawing: Vec<(String, String)>,
    pub capture: Option<Captured>,
    /// Counts the captures that were asked for: only the last one lands.
    asked: u64,
    pub shift: Entity<Input>,
    pub band: Entity<Input>,
}

/// A scope capture laid over the simulation.
pub struct Captured {
    pub name: String,
    /// Where it is, and how it was on the disk when it was read.
    path: PathBuf,
    watched: Watched,
    /// Which capture this is, and how often it was read again: a late reading does not land over a newer one.
    turn: (u64, u64),
    pub time: Vec<f64>,
    /// Name, unit (empty when the file gives none) and samples of each channel.
    pub channels: Vec<(String, String, Vec<f64>)>,
    pub channel: usize,
    pub trace: Option<String>,
    /// Why its time cannot be laid on the run, and whether its end may be missing.
    pub untimed: Option<String>,
    pub cut: bool,
    /// The rows that were not read because they have more cells than the heading.
    pub torn: Option<String>,
    pub band: Option<Band>,
    pub said: String,
}

impl Captured {
    /// For a file that has its samples: why they are not those of its own file any more, and that file as it was at the last look.
    pub(crate) fn on_disk(&self) -> (Option<String>, Inputs) {
        (self.watched.said.clone(), self.watched.inputs.clone())
    }

    /// The samples of the file, in the place of those before.
    fn take(&mut self, k: voltage::scope::Capture) {
        (self.untimed, self.cut, self.torn) = (against::untimed(&k), !k.whole, voltage::scope::torn(&k.notes).map(String::from));
        self.time = k.time;
        self.channels = k.channels.into_iter().map(|ch| (ch.name, ch.unit.unwrap_or_default(), ch.samples)).collect();
    }

    /// What its file gave when it was read again. None: it is not there. The channel that was picked stays, by its name. Back
    /// comes the line for the person, when there is something new to say, and whether it is good.
    fn take_again(&mut self, read: Result<Option<voltage::scope::Capture>, Unread>) -> (Option<String>, bool) {
        let shut = read.as_ref().is_err_and(Unread::is_shut);
        let picked = self.channels.get(self.channel).map(|c| c.0.clone()).unwrap_or_default();
        let why = match read {
            Ok(Some(k)) => match k.channels.iter().position(|c| c.name == picked) {
                Some(i) => {
                    self.channel = i;
                    self.take(k);
                    self.watched.said = None;
                    return (Some(format!("{} changed on disk and was read again.", self.name)), true);
                }
                None => format!("{} has no channel {picked} any more. Add the capture again.", self.name),
            },
            Ok(None) => format!("{} is no longer there.", self.name),
            Err(e) => unread(&self.name, &e.why()),
        };
        (self.watched.refuse(why.clone(), shut).then_some(why), false)
    }
}

impl Captured {
    /// PASS only when all of the capture was read and compared, and lies inside the band.
    pub(crate) fn verdict(&self) -> Held {
        match self.band.as_ref().map(Band::exit) {
            Some(3) => Held::Crossed,
            Some(0) if self.torn.is_none() => Held::Held,
            _ => Held::NotChecked(self.said.clone()),
        }
    }
}

impl Limits {
    pub fn new(theme: &quarter_shell::theme::Theme, cx: &mut Context<Volt>) -> Limits {
        let text = cx.new(|cx| Area::new("", HINT, Tongue::Plain, theme.clone(), cx));
        cx.subscribe(&text, |s: &mut Volt, _, e, cx| {
            if matches!(e, AreaEvent::Changed) {
                s.hold_limits(cx);
                s.keep_limits(cx);
                cx.notify();
            }
        })
        .detach();
        let input = |hint: &str, start: &str, cx: &mut Context<Volt>| {
            let i = cx.new(|cx| {
                let mut i = Input::new(hint, theme.clone(), cx);
                i.set(start, cx);
                i
            });
            cx.subscribe(&i, |s: &mut Volt, _, e, cx| {
                if matches!(e, InputEvent::Changed | InputEvent::Enter { .. }) {
                    s.hold_capture(cx);
                }
            })
            .detach();
            i
        };
        let shift = input("Shift, such as -1 ms", "0 s", cx);
        let band = input("Band, such as 0.1 V, 50 us", "0.1 V, 50 us", cx);
        Limits { text, was: None, last: None, other: false, verdicts: vec![], bad: vec![], count: 0, in_drawing: 0, unread_in_drawing: vec![], capture: None, asked: 0, shift, band }
    }
}

/// The "Of" column of the verdicts holds a curve's name with its step, "V(out) [V2=10] maximum". A longer one goes on to a
/// second line: it says which curve the verdict is of. The table's cell ends a long line in "…", and a child inherits that
/// even when it may wrap: only with a line count does it wrap first.
const OF_WIDE: f32 = 200.;

#[cfg(test)]
mod of_tests {
    #[test]
    fn the_curve_of_a_verdict_is_not_cut() {
        // Mono label type is 7.2 wide, and the cell has its padding on both sides.
        assert!(super::OF_WIDE >= "V(out) [V2=10] maximum".len() as f32 * 7.2 + 2. * quarter_kit::scale::S3);
        // The page, without this test's own words.
        let src = include_str!("limits.rs").split_once("\nimpl Volt {").unwrap().1;
        assert!(src.contains("(OF_WIDE, div().whitespace_normal().line_clamp(4)") && !src.contains("(150., div().truncate()"));
    }
}

impl Volt {
    /// Reads the limits beside a drawing that was opened, or none.
    pub fn load_limits(&mut self, cx: &mut Context<Self>) {
        let at = self.file.as_ref().map(|f| sim_check::beside(f));
        let text = at.as_ref().map_or(Ok(None), |at| text_on_disk(at)).unwrap_or_else(|why| {
            // The box is empty, and that does not mean that there are no limits.
            self.behind.limits.shut(unread(&at.as_ref().map(|at| name_of(at)).unwrap_or_default(), &why));
            None
        });
        (self.limits.was, self.limits.last, self.limits.other) = (text.clone(), None, false);
        self.limits.capture = None;
        let t = text.unwrap_or_default();
        self.limits.text.update(cx, |a, cx| a.load(&t, cx));
        self.hold_limits(cx);
    }

    /// Holds every limit that can be read against the answer of the drawing as it is.
    pub fn hold_limits(&mut self, cx: &mut Context<Self>) {
        let text = self.limits.text.read(cx).text().to_string();
        self.drop_spread_of_other_limits(&text);
        let (mut all, bad) = sim_check::read_lines(&text);
        // The limits written in the drawing as `* limit ...` comments are held with those in the box. One that cannot be read
        // is said, as a line of the box is.
        let (written, unread) = sim_check::in_drawing(&self.answer.netlist);
        self.limits.in_drawing = written.len();
        self.limits.unread_in_drawing = unread;
        all.all.extend(written);
        self.limits.count = all.all.len();
        // With no curve and no fault nothing was worked out, or it was before a change: there is no verdict to give.
        let nothing = self.answer.plots.is_empty() && self.answer.faults.is_empty();
        self.limits.verdicts = if all.all.is_empty() || self.working || nothing { vec![] } else { sim_check::check(&self.answer, &all) };
        // What looks like a limit and was not read as one is a line of the list, as in the command.
        if !self.working && !nothing {
            let alike = sim_check::unsaid(&self.desk.sheet, all.all.len());
            self.limits.count += alike.len();
            self.limits.verdicts.extend(alike);
            // Also with no limit left: the limits may be what is missing.
            if self.cut {
                self.limits.count += 1;
                self.limits.verdicts.push(sim_check::not_checked("The drawing".into(), format!("{CUT}. Open the whole file, or save this one if it is whole.")));
            }
            // Also with no limit here: a PASS is not one of the limits in the file.
            if self.limits.other {
                self.limits.count += 1;
                self.limits.verdicts.push(sim_check::not_checked("The limits file".into(), "It holds other limits than the ones here, and they were not read. Open the drawing again to read them.".into()));
            }
        }
        // Of a file that changed on the disk and is not read in, no verdict holds: not a PASS and not a FAIL.
        let gone: Vec<Verdict> = [("The drawing", &self.behind.drawing.said), ("The limits file", &self.behind.limits.said), ("The model files", &self.behind.models.watched.said)].into_iter()
            .filter_map(|(place, why)| why.as_ref().map(|w| sim_check::not_checked(place.into(), w.clone())))
            .collect();
        if !gone.is_empty() {
            (self.limits.count, self.limits.verdicts) = (gone.len(), gone);
        }
        self.limits.bad = bad;
        self.hold_capture(cx);
    }

    /// Whether the box holds limits that no file has.
    pub fn limits_unkept(&self, cx: &gpui::App) -> bool {
        let text = self.limits.text.read(cx).text();
        match &self.limits.was {
            Some(was) => was.replace("\r\n", "\n") != text,
            None => !text.trim().is_empty(),
        }
    }

    /// What a draft of the box was made from: the file as it was read or written last, also when it is gone and nobody typed since. Empty
    /// when no file held these limits. With the line ends of the box.
    pub(crate) fn limits_were(&self, cx: &gpui::App) -> String {
        known(self.limits.was.as_deref(), self.limits.last.as_deref(), self.limits.text.read(cx).text()).unwrap_or_default().replace("\r\n", "\n")
    }

    /// After each change in the box.
    pub fn keep_limits(&mut self, cx: &mut Context<Self>) {
        self.typed_beside = true;
        if let Err(why) = self.write_limits(false, cx) {
            self.say(why, false, cx);
        }
    }

    /// Writes the limits beside the drawing, or says why not. A file changed by someone else since it was read is left as it
    /// is, and then the verdicts say that its limits are not checked.
    /// `moved`: the drawing has another name now, so what lies beside it is not what was read here.
    pub(crate) fn write_limits(&mut self, moved: bool, cx: &mut Context<Self>) -> Result<(), String> {
        let before = (self.limits.other, self.behind.limits.said.clone());
        let done = self.write_beside(moved, cx);
        // The file now holds what the box holds: what this window wrote is no change of another program. And other limits that
        // were found there are told already, and nothing passes until the drawing is opened again.
        if (done.is_ok() || (self.limits.other && self.behind.limits.said.is_none())) && let Some(f) = &self.file {
            self.behind.limits = Watched::of(&sim_check::beside(f));
        }
        if before != (self.limits.other, self.behind.limits.said.clone()) {
            self.drop_spread();
            self.hold_limits(cx);
        }
        done
    }

    /// Looks at the drawing, its limits file and its models on the disk, and reads what another program wrote. `now`: without
    /// waiting for a second look, as before a report. True when the answer on the screen is not the one from before the call.
    pub fn look_behind(&mut self, now: bool, cx: &mut Context<Self>) -> bool {
        // No verdict and no report rests on the capture that is laid over the curves.
        self.look_at_capture(now, cx);
        let Some(file) = self.file.clone() else { return false };
        let before = self.behind.said();
        for w in [&mut self.behind.drawing, &mut self.behind.limits, &mut self.behind.models.watched] {
            w.look(now);
        }
        // Only over the drawing itself, and never under a hand that drags or writes a name on the sheet.
        let read = self.front() == Front::Circuit && self.drag.is_none() && self.name_box.is_none() && self.behind.ready() && self.read_behind(&file, cx);
        if !read && before == self.behind.said() {
            return false;
        }
        self.drop_spread();
        self.hold_limits(cx);
        cx.notify();
        true
    }

    /// Reads what nobody writes any more. True when something in the window was read anew.
    fn read_behind(&mut self, drawing: &Path, cx: &mut Context<Self>) -> bool {
        // What is not read, and what is, for the line at the foot.
        let (mut not, mut done) = (vec![], vec![]);
        let at = sim_check::beside(drawing);
        let (draws, holds) = (self.behind.drawing.take_due(), self.behind.limits.take_due());
        // The limits come first. The drawing is opened together with its limits file, and that would empty a box which holds
        // the only copy: also when the file went only a moment ago.
        let disk = if draws || holds { text_on_disk(&at) } else { Ok(None) };
        let mut limits = None;
        // A file has the limits of the box again, so they are not the only copy any more.
        let mut kept = false;
        if holds || (draws && self.limits.was.is_some() && disk == Ok(None)) {
            let (gone, shut) = (disk == Ok(None), disk.is_err());
            let typed = self.limits.text.read(cx).text().to_string();
            let was = known(self.limits.was.as_deref(), self.limits.last.as_deref(), &typed).map(String::from);
            match settled_limits(&name_of(&at), disk, was.as_deref(), &typed, self.limits.other) {
                Then::Same => {
                    if !gone {
                        (self.limits.was, self.limits.last, kept) = (was, None, true);
                    }
                    let said = self.behind.limits.said.take();
                    self.holds_again(said);
                }
                Then::Not(mut why) => {
                    if gone {
                        // No file has them now, so closing asks, and they come back after a crash.
                        if let Some(was) = self.limits.was.take() {
                            self.limits.last = Some(was);
                        }
                        if !typed.trim().is_empty() {
                            why += " The limits stay in the box, and Save writes them again.";
                        }
                    }
                    if self.behind.limits.refuse(why.clone(), shut) {
                        not.push(why);
                    }
                }
                Then::Read(text) => {
                    // Nothing typed is lost by it. So the drawing may be opened again too, and no draft of the box comes back then.
                    self.drafts.done(&at);
                    (self.limits.was, limits, kept) = (Some(typed), Some(text), true);
                }
            }
        }
        // Nor was a drawing read that changed while the box had the only copy.
        if draws || (kept && self.behind.drawing.said.is_some()) {
            let all_saved = self.close_question(cx).is_none();
            let disk = sheet_on_disk(drawing);
            let shut = disk.as_ref().is_err_and(Unread::is_shut);
            match settled_drawing(&name_of(drawing), disk.map_err(Unread::why), self.desk.saved(), self.cut, all_saved) {
                Then::Same => {
                    let said = self.behind.drawing.said.take();
                    self.holds_again(said);
                }
                Then::Not(why) => {
                    if self.behind.drawing.refuse(why.clone(), shut) {
                        not.push(why);
                    }
                }
                // It reads the limits and the models too.
                Then::Read(()) => {
                    if self.open_again(drawing, cx) {
                        return true;
                    }
                }
            }
        }
        let mut read = false;
        if let Some(text) = limits {
            self.behind.limits.said = None;
            (self.limits.was, self.limits.last, self.limits.other) = (Some(text.clone()), None, false);
            self.limits.text.update(cx, |a, cx| a.load(&text, cx));
            // Worked out again: the models beside the drawing may have changed with the limits.
            if self.answer != Answer::default() {
                self.run(Duration::ZERO, cx);
            }
            done.push(format!("{} changed on disk and was read again.", name_of(&at)));
            read = true;
        }
        if self.behind.models.watched.take_due() {
            match can_be_opened(&self.behind.models.files) {
                Err(why) => {
                    if self.behind.models.watched.refuse(why.clone(), true) {
                        not.push(why);
                    }
                }
                // What was said stands until the run is there: it brings the files that it read.
                Ok(()) if self.working || self.answer != Answer::default() => {
                    done.push(format!("{} The drawing is worked out again.", self.behind.models.watched.said.as_deref().unwrap_or("The model files changed on disk.")));
                    self.run(Duration::ZERO, cx);
                    read = true;
                }
                // There is no answer that they could change.
                Ok(()) => self.behind.models = Models::default(),
            }
        }
        let good = not.is_empty();
        not.append(&mut done);
        if !not.is_empty() {
            self.say(not.join(" "), good, cx);
        }
        read
    }

    /// A file holds what was read from it after all: what was said of it goes from the line at the foot too.
    fn holds_again(&mut self, said: Option<String>) {
        if said.is_some() && self.notice.as_ref().map(|n| &n.0) == said.as_ref() {
            self.notice = None;
        }
    }

    /// Opens the drawing again. The view, the curves, those that were typed, the kept run and what was laid over them stay.
    /// False when it was not opened: `open` says why, and it is tried again at the next look.
    fn open_again(&mut self, f: &Path, cx: &mut Context<Self>) -> bool {
        let (below, zoom, pan, fit, worst, shown) = (self.below, self.zoom, self.pan, self.fit, self.spread.on, self.shown);
        let traces = std::mem::take(&mut self.traces);
        let measured = std::mem::take(&mut self.measured);
        let capture = self.limits.capture.take();
        self.tune.stays = true;
        self.open(f, cx);
        self.tune.stays = false;
        (self.below, self.zoom, self.pan, self.fit, self.spread.on) = (below, zoom, pan, fit, worst);
        (self.traces, self.measured, self.limits.capture) = (traces, measured, capture);
        if self.shown == shown {
            self.behind.drawing.wait = Wait::Again;
            return false;
        }
        let told = format!("{} changed on disk and was read again.", name_of(f));
        if self.notice.is_some() { self.say_too(told, cx) } else { self.say(told, true, cx) }
        true
    }

    fn write_beside(&mut self, moved: bool, cx: &gpui::App) -> Result<(), String> {
        let Some(f) = self.file.as_ref().map(|f| sim_check::beside(f)) else {
            self.limits.other = false;
            return Ok(());
        };
        let text = self.limits.text.read(cx).text().to_string();
        let now = match text_on_disk(&f) {
            Ok(now) => now,
            // Nobody knows what it holds: it is not written over, and nothing here passes for it.
            Err(why) => {
                if moved {
                    (self.limits.was, self.limits.last) = (None, None);
                }
                self.behind.limits.shut(unread(&name_of(&f), &why));
                return Err(format!("{} could not be read, so it was not written over: {why}. When it can be read, save again.", f.display()));
            }
        };
        self.limits.other = false;
        // Limits with other line ends are the same limits: such a file stays as it is.
        let plain = |t: &Option<String>| t.as_ref().map(|t| t.replace("\r\n", "\n"));
        let there = plain(&now);
        if there.as_ref() == Some(&text) || (now.is_none() && text.trim().is_empty()) {
            self.drafts.done(&f);
            (self.limits.was, self.limits.last) = (now, None);
            return Ok(());
        }
        if moved {
            (self.limits.was, self.limits.last) = (None, None);
        }
        // Said also when nothing was typed here: what is held on the screen is not what the file says.
        if now.is_some() && self.limits.was.is_none() {
            self.limits.other = true;
            let mine = if text.trim().is_empty() { "" } else { ", and yours were not written" };
            return Err(format!("Other limits are already in {}, and they were not read here: they were kept{mine}. Open the drawing again to see them.", f.display()));
        }
        if now.is_some() && there != plain(&self.limits.was) {
            self.limits.other = true;
            return Err(format!("{} was changed by another program, so it was not written over, and its limits are not checked here. Open the drawing again to read it.", f.display()));
        }
        quarter_link::whole(&f, &text).map_err(|e| format!("The limits were not saved: {e}. When {} can be written, save again.", f.display()))?;
        self.drafts.done(&f);
        (self.limits.was, self.limits.last) = (Some(text), None);
        Ok(())
    }

    pub fn ask_capture(&mut self, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt: Some("Lay over the curves".into()) });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(p))) = rx.await
                && let Some(f) = p.first()
            {
                this.update(cx, |s, cx| s.add_capture(f, cx)).ok();
            }
        })
        .detach();
    }

    /// Reads a scope's CSV file to lay over the simulation.
    pub fn add_capture(&mut self, f: &Path, cx: &mut Context<Self>) {
        // Read away from the window: a long capture takes seconds.
        let (path, shown) = (f.to_path_buf(), f.display().to_string());
        self.limits.asked += 1;
        let (drawing, asked) = (self.opened, self.limits.asked);
        self.say(format!("Reading {}…", name_of(f)), true, cx);
        let work = cx.background_spawn(async move {
            // Taken right before it is read: a change while it is read is then seen as one.
            let watched = Watched::of(&path);
            let read = capture_on_disk(&path).map_err(Unread::why);
            (path, watched, read)
        });
        cx.spawn(async move |this, cx| {
            let (path, watched, read) = work.await;
            this.update(cx, |s, cx| {
                // Another drawing can be in front by now, or another capture was asked for.
                if s.opened == drawing && s.limits.asked == asked {
                    s.capture_read(read, path, watched, shown, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// Looks at the file of the capture that is laid over the curves. When it changed, the band says nothing until the file was
    /// read again.
    fn look_at_capture(&mut self, now: bool, cx: &mut Context<Self>) {
        let front = self.front() == Front::Circuit;
        let Some(k) = &mut self.limits.capture else { return };
        let before = k.watched.said.clone();
        k.watched.look(now);
        let moved = before != k.watched.said;
        if front && k.watched.take_due() {
            self.read_capture_again(cx);
        }
        if moved {
            self.hold_capture(cx);
        }
    }

    fn read_capture_again(&mut self, cx: &mut Context<Self>) {
        let Some(k) = &mut self.limits.capture else { return };
        k.turn.1 += 1;
        let (turn, path) = (k.turn, k.path.clone());
        let work = cx.background_spawn(async move { if is_gone(&path) { Ok(None) } else { capture_on_disk(&path).map(Some) } });
        cx.spawn(async move |this, cx| {
            let read = work.await;
            this.update(cx, |s, cx| {
                // Another capture, or a newer reading, took its place. One that changed meanwhile is read once more.
                if let Some(k) = s.limits.capture.as_mut().filter(|k| k.turn == turn && k.watched.wait == Wait::Nothing) {
                    let (text, good) = k.take_again(read);
                    if let Some(text) = text {
                        s.say(text, good, cx);
                    }
                    s.hold_capture(cx);
                }
            })
            .ok();
        })
        .detach();
    }

    fn capture_read(&mut self, read: Result<voltage::scope::Capture, String>, path: PathBuf, watched: Watched, shown: String, cx: &mut Context<Self>) {
        self.notice = None;
        match read {
            Ok(k) if !k.channels.is_empty() => {
                let trace = self.traces.iter().find(|t| t.on && !self.tune.has(&t.name)).map(|t| t.name.clone()).or_else(|| Some("V(out)".into()));
                let mut laid = Captured { name: name_of(&path), path, watched, turn: (self.limits.asked, 0), time: vec![], channels: vec![], channel: 0, trace, untimed: None, cut: false, torn: None, band: None, said: String::new() };
                laid.take(k);
                self.limits.capture = Some(laid);
                self.below = Below::Limits;
                self.hold_capture(cx);
            }
            Ok(_) => self.say(format!("{shown} has no channel."), false, cx),
            Err(e) => self.say(format!("Could not read a capture from this file: {e}. {CAPTURE_HELP}"), false, cx),
        }
    }

    /// A curve of the run in time by its name with its unit, on the points of its own run of a `.step`.
    fn trace_in_time(&self, name: &str) -> Option<(Vec<f64>, Vec<f64>, &'static str)> {
        let p = self.plot().filter(|p| p.axis_unit == "s")?;
        self.answer.curve(p, name).map(|(p, s)| (p.x.clone(), s.values.clone(), if s.unit.is_empty() { "V" } else { s.unit }))
    }

    /// Lays the capture over the curve it is held against, with the band: it says the largest difference and the first
    /// point outside, and draws both edges of the band on the curves with a cursor on that point.
    pub fn hold_capture(&mut self, cx: &mut Context<Self>) {
        let shift = self.limits.shift.read(cx).text().to_string();
        let band = self.limits.band.read(cx).text().to_string();
        let sim = self.limits.capture.as_ref().and_then(|k| k.trace.as_ref()).and_then(|n| self.trace_in_time(n));
        let Some(k) = &mut self.limits.capture else { return self.draw_curves(cx) };
        // The band of a current is in amperes, and the words are in the unit of the curve.
        let of = sim.as_ref().map_or("V", |s| s.2);
        let (by, tol) = (against::shift(&shift), against::tolerance_in(&band, of));
        let Some((name, is, samples)) = k.channels.get(k.channel).cloned() else { return };
        let trace = k.trace.clone().unwrap_or_default();
        // As the command does: a channel in another unit, or a time without one, is not inside a band.
        let unlike = against::unlike_in((name.as_str(), is.as_str()), (trace.as_str(), of)).or_else(|| k.untimed.clone());
        let changed = k.watched.said.clone();
        k.band = None;
        k.said = match (&sim, by, tol) {
            _ if changed.is_some() => format!("Not checked: {}", changed.unwrap_or_default()),
            (None, ..) if self.answer.plots.iter().any(|p| p.axis_unit == "s") => format!("{trace} is not a curve of this run. Pick the curve to compare with, after \"against\"."),
            (None, ..) => "Work the drawing out in time (Time, then Run) to lay the capture over it.".into(),
            (_, None, _) => "The shift is a time, such as -1 ms.".into(),
            _ if unlike.is_some() => format!("Not checked: {}", unlike.unwrap_or_default()),
            (_, _, None) if of == "V" => "The band is in volts and seconds, such as 0.1 V, 50 us.".into(),
            (_, _, None) => format!("The band around {trace} is in {of} and seconds, such as 0.1 {of}, 50 us."),
            (Some((x, y, _)), Some(by), Some(tol)) => {
                let largest = against::largest((&k.time, &samples), (x, y), by).map(|l| against::words(&l, of)).unwrap_or_else(|| "they share no time: change the shift".into());
                match against::undecided(&self.answer, (&k.time, &samples), (x, y), by, tol) {
                    Some(why) => format!("{}. {}", capitalised(&largest), capitalised(&why)),
                    None => {
                        let b = against::band((&k.time, &samples), (x, y), by, tol);
                        let said = format!("{}. {}", capitalised(&largest), capitalised(&against::band_words(&b, tol, of)));
                        // What came after the end of a file that was cut off was never compared: no pass.
                        if k.cut && b.exit() == 0 {
                            format!("{said}. Not checked: the capture has fewer samples than it says, or no line break at its end, as in a file that was cut off.")
                        } else if self.cut && b.exit() == 0 {
                            format!("{said}. Not checked: {CUT}.")
                        } else if let Some(why) = self.behind.answer_said().filter(|_| b.exit() == 0) {
                            format!("{said}. Not checked: {why}")
                        } else {
                            k.band = Some(b);
                            said
                        }
                    }
                }
            }
        };
        if let Some(why) = &k.torn {
            k.said = format!("{} Not checked: {why}", k.said);
        }
        self.draw_curves(cx);
        cx.notify();
    }

    /// The capture and the edges of its band, for the curves; and the time of the first point outside.
    pub fn capture_curves(&self, cx: &gpui::App) -> (Vec<Curve>, Option<f64>) {
        let Some(k) = &self.limits.capture else { return (vec![], None) };
        let Some((name, unit, samples)) = k.channels.get(k.channel) else { return (vec![], None) };
        let by = against::shift(self.limits.shift.read(cx).text()).unwrap_or(0.);
        let ink = quarter_kit::c(self.theme.ink_2);
        let mut out = vec![Curve { name: format!("{name}, {}", k.name).into(), unit: match unit.as_str() { "V" | "" => "V", "A" => "A", _ => "" }, ink, x: Rc::new(k.time.iter().map(|t| t + by).collect()), y: Rc::new(samples.clone()), run: 0, dashed: false }];
        let edges = k.trace.as_ref().and_then(|n| self.trace_in_time(n));
        let of = edges.as_ref().map_or("V", |e| e.2);
        if let (Some((x, y, _)), Some(tol)) = (edges, against::tolerance_in(self.limits.band.read(cx).text(), of)) {
            let (lo, hi) = against::band_edges(&x, &y, tol);
            let x = Rc::new(x);
            let soft = quarter_kit::c(self.theme.ink_3);
            out.push(Curve { name: "band, low".into(), unit: of, ink: soft, x: x.clone(), y: Rc::new(lo), run: 0, dashed: true });
            out.push(Curve { name: "band, high".into(), unit: of, ink: soft, x, y: Rc::new(hi), run: 0, dashed: true });
        }
        (out, k.band.as_ref().and_then(|b| b.first_out.map(|f| f.0)))
    }

    /// The capture that the report speaks of: what was compared, what came out, and the curves. None without a capture.
    pub(crate) fn compared(&self, cx: &gpui::App) -> Option<Compared> {
        let k = self.limits.capture.as_ref()?;
        let (channel, unit, samples) = k.channels.get(k.channel)?;
        let trace = k.trace.clone().unwrap_or_default();
        let shift = self.limits.shift.read(cx).text().to_string();
        let band = self.limits.band.read(cx).text().to_string();
        let mut c = Compared {
            file: k.name.clone(),
            channel: channel.clone(),
            unit: unit.clone(),
            trace: trace.clone(),
            shift: shift.clone(),
            band: band.clone(),
            answer: k.verdict(),
            said: k.said.clone(),
            counted: k.band.as_ref().map(|b| (b.outside, b.points)),
            others: k.channels.iter().enumerate().filter(|(i, _)| *i != k.channel).map(|(_, c)| c.0.clone()).collect(),
            sha256: None,
            made_up: false,
            time: vec![],
            capture: vec![],
            simulated: vec![],
            low: vec![],
            high: vec![],
        };
        // Of a file that changed since it was read, neither its sum nor its curves are shown.
        if k.watched.said.is_some() {
            return Some(c);
        }
        if let Ok(bytes) = std::fs::read(&k.path) {
            c.made_up = bytes.starts_with(b"Made up by Quarter");
            c.sha256 = Some(quarter_report::sha256(&bytes));
        }
        if let (Some((x, y, of)), Some(by)) = (self.trace_in_time(&trace), against::shift(&shift)) {
            let edges = against::tolerance_in(&band, of).map(|tol| against::band_edges(&x, &y, tol));
            for (t, v) in k.time.iter().zip(samples) {
                let at = t + by;
                let Some(s) = voltage::measure::value_at(&x, &y, at) else { continue };
                c.time.push(at);
                c.capture.push(*v);
                c.simulated.push(s);
                if let Some((lo, hi)) = &edges {
                    c.low.push(voltage::measure::value_at(&x, lo, at).unwrap_or(f64::NAN));
                    c.high.push(voltage::measure::value_at(&x, hi, at).unwrap_or(f64::NAN));
                }
            }
        }
        Some(c)
    }

    /// The capture that goes with the worked example, for somebody who has no scope file at hand.
    pub fn add_example_capture(&mut self, cx: &mut Context<Self>) {
        match voltage::captures_sample::put_worked(&std::env::temp_dir().join("quarter-voltage-example")) {
            Ok(f) => self.add_capture(&f, cx),
            Err(e) => self.say(e, false, cx),
        }
    }

    /// The Limits tab: the limit lines at the left, each verdict at the right, the capture below.
    pub fn limits_page(&self, cx: &Context<Self>) -> AnyElement {
        let t = &self.theme;
        let row = |i: usize, v: &Verdict| {
            let (word, ink) = match &v.answer {
                Held::Held => ("PASS", t.added_ink),
                Held::Crossed => ("FAIL", t.removed_ink),
                Held::NotChecked(_) => ("Not checked", t.ink_3),
            };
            let found = if v.found.is_empty() { "–".to_string() } else { format!("{}, limit {}", v.found, v.range()) };
            let line = quarter_kit::pieces::table_row(t, i, [
                (115., div().font_weight(FontWeight::MEDIUM).text_color(c(ink)).child(word).into_any_element()),
                (OF_WIDE, div().whitespace_normal().line_clamp(4).font_family(t.font_mono).child(if v.what == sim_check::VALUE { v.place.join(" ") } else { format!("{} {}", v.place.join(" "), v.what.to_lowercase()) }).into_any_element()),
                (0., div().text_color(c(if matches!(v.answer, Held::Crossed) { t.removed_ink } else { t.ink_2 })).child(found).into_any_element()),
            ])
            .min_h(px(32.));
            // Why it was not checked is a sentence: it stands under its row in full, and is never cut.
            let why = v.answer.why().to_string();
            div().flex().flex_col().child(line).when(!why.is_empty(), |d| d.child(div().pl(px(127.)).pr_2().pb_1().text_size(px(quarter_kit::scale::LABEL)).text_color(c(t.ink_3)).child(why)))
        };
        let verdicts = div().id("verdicts").flex().flex_col().flex_1().min_w_0().min_h_0().overflow_y_scroll().follows_focus()
            .when(self.limits.verdicts.is_empty() && self.limits.bad.is_empty() && self.limits.unread_in_drawing.is_empty(), |d| d.child(div().p_2().text_color(c(t.ink_3)).child(if self.working { "Working it out…" } else { "Type a limit at the left. After each run it says PASS, FAIL or Not checked, one row for each curve and each step." })))
            .when(!self.limits.verdicts.is_empty(), |d| d.child(div().px_2().py_1().font_weight(FontWeight::MEDIUM).text_color(c(if self.limits.verdicts.iter().any(|v| v.answer == Held::Crossed) { t.removed_ink } else { t.ink })).child(sim_check::headline(&self.limits.verdicts, self.limits.count))))
            .when(!self.limits.verdicts.is_empty(), |d| d.child(quarter_kit::pieces::table_head(t, [(115., div().child("Verdict").into_any_element()), (OF_WIDE, div().child("Of").into_any_element()), (0., div().child("Found").into_any_element())])))
            // Failures first, then what was not checked, then what passed, as in every other list of results.
            .children({
                let mut sorted: Vec<&Verdict> = self.limits.verdicts.iter().collect();
                sorted.sort_by_key(|v| match v.answer { Held::Crossed => 0, Held::NotChecked(_) => 1, Held::Held => 2 });
                sorted.into_iter().enumerate().map(|(i, v)| row(i, v)).collect::<Vec<_>>()
            })
            .children(self.limits.unread_in_drawing.iter().map(|(text, why)| div().px_2().py_1().text_size(px(quarter_kit::scale::LABEL)).text_color(c(t.changed_ink)).child(format!("The limit \"{text}\" in the drawing is not read: {why}."))))
            .children(self.limits.bad.iter().map(|(n, why)| div().px_2().py_1().text_size(px(quarter_kit::scale::LABEL)).text_color(c(t.changed_ink)).child(format!("Line {n} is not read: {why}."))));
        let text = div().flex().flex_col().flex_none().w(px(300.)).min_h_0().gap_1()
            .child(small_title(t, "Limits"))
            .child(div().flex_1().min_h_0().rounded_lg().bg(c(t.surface_hover)).p_1p5().font_family(t.font_mono).text_size(px(quarter_kit::scale::LABEL)).child(self.limits.text.clone()))
            .child(div().text_size(px(quarter_kit::scale::NOTE)).text_color(c(t.ink_3)).child(match (self.limits.in_drawing, self.file.is_some()) { (0, true) => "Kept beside the drawing.".to_string(), (0, false) => "Save the drawing, and they are kept beside it.".to_string(), (1, _) => "One more limit is written in the drawing, as a comment line.".to_string(), (n, _) => format!("{n} more limits are written in the drawing, as comment lines.") }));
        let capture = match &self.limits.capture {
            None => div().flex().items_center().gap_2().child(button(t, "add-capture", "Add scope capture…", Some("folder-open"), Kind::Quiet, cx.listener(|s, _, _, cx| s.ask_capture(cx)))).child(div().text_size(px(quarter_kit::scale::LABEL)).text_color(c(t.ink_3)).child("A scope's CSV file over a curve in time, with a band around it."))
                .when(self.example_capture, |d| d.child(button(t, "example-capture", "Try an example capture", Some("chart-line"), Kind::Quiet, cx.listener(|s, _, _, cx| s.add_example_capture(cx))).debug_selector(|| "example-capture".into()))),
            Some(k) => {
                let channels = k.channels.iter().enumerate().map(|(i, (n, ..))| quarter_kit::pieces::chip(t, SharedString::from(format!("channel {n}")), n.clone(), i == k.channel).on_click(cx.listener(move |s, _, _, cx| {
                    if let Some(k) = &mut s.limits.capture {
                        k.channel = i;
                    }
                    s.hold_capture(cx);
                })));
                let traces = self.plot().into_iter().flat_map(|p| p.series.iter()).filter(|s| s.name.starts_with("V(") && !s.inner).take(6).map(|x| {
                    let n = x.name.clone();
                    quarter_kit::pieces::chip(t, SharedString::from(format!("trace {n}")), n.clone(), k.trace.as_deref() == Some(n.as_str())).on_click(cx.listener(move |s, _, _, cx| {
                        if let Some(k) = &mut s.limits.capture {
                            k.trace = Some(n.clone());
                        }
                        s.hold_capture(cx);
                    }))
                });
                let ink = match k.band.as_ref().map(Band::exit) {
                    Some(0) => t.added_ink,
                    Some(3) => t.removed_ink,
                    _ => t.ink_2,
                };
                div().flex().flex_col().gap_1()
                    .child(div().flex().flex_wrap().items_center().gap_1()
                        .child(div().font_weight(FontWeight::MEDIUM).child(k.name.clone()))
                        .children(channels)
                        .child(div().px_1().text_color(c(t.ink_3)).child("against"))
                        .children(traces)
                        .child(div().w(px(130.)).child(quarter_kit::pieces::field(t, self.limits.shift.clone(), "", false)))
                        .child(div().w(px(160.)).child(quarter_kit::pieces::field(t, self.limits.band.clone(), "", false)))
                        .child(icon_button(t, "capture-x", "x", "Take the capture away", false, cx.listener(|s, _, _, cx| {
                            s.limits.capture = None;
                            s.draw_curves(cx);
                            cx.notify();
                        }))))
                    // The word first: a colour alone does not say it.
                    .child(div().text_size(px(quarter_kit::scale::LABEL)).text_color(c(ink)).child(if self.working { "Working it out…".to_string() } else { format!("{}: {}", k.verdict().word(), k.said) }))
            }
        };
        div().id("limits").flex().flex_col().flex_1().min_h_0().gap_2().p_2()
            .child(div().flex().flex_1().min_h_0().gap_3().child(text).child(verdicts))
            .child(capture)
            .into_any_element()
    }
}

#[cfg(test)]
mod window_tests {
    use super::*;

    /// A capture laid over the curves was read on the window's own thread, which froze it for a long one.
    #[gpui::test]
    fn a_capture_is_read_beside_the_window(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("voltage-ui-lay-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("scope.csv");
        std::fs::write(&file, "Time (s),CH1 (V)\n0,0\n0.001,1\n0.002,0\n").unwrap();
        cx.update(|cx| quarter_kit::settings::init("Voltage", &[], cx));
        let (v, cx) = cx.add_window_view(|window, cx| Volt::new(None, window, cx));
        v.update(cx, |v, cx| {
            v.new_drawing(cx);
            v.add_capture(&file, cx);
            assert!(v.limits.capture.is_none(), "the click itself read the file");
        });
        cx.run_until_parked();
        assert!(v.read_with(cx, |v, _| v.limits.capture.is_some()));
        // One asked for over a drawing does not land on the drawing that came after it.
        v.update(cx, |v, cx| {
            v.add_capture(&file, cx);
            v.new_drawing(cx);
        });
        cx.run_until_parked();
        assert!(v.read_with(cx, |v, _| v.limits.capture.is_none()));
        std::fs::remove_dir_all(&dir).ok();
    }

    /// The window said "inside the band of 100 V" of amperes, of a time without a unit and of a file that was cut off, where the
    /// command does not. The band is wide on purpose: only the reasons stand between these files and a pass.
    #[gpui::test]
    fn a_capture_in_another_unit_is_not_inside_a_band(cx: &mut gpui::TestAppContext) {
        let dir = std::env::temp_dir().join(format!("voltage-ui-units-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let rows = (0..=2000).fold(String::new(), |s, i| s + &format!("{:.5},1\n", f64::from(i) * 1e-5));
        cx.update(|cx| quarter_kit::settings::init("Voltage", &[], cx));
        let (v, cx) = cx.add_window_view(|window, cx| Volt::new(None, window, cx));
        v.update(cx, |v, cx| v.open_sample(voltage::samples::SAMPLES.iter().find(|s| s.id == "rc").unwrap(), cx));
        cx.executor().advance_clock(std::time::Duration::from_secs(5));
        cx.run_until_parked();
        let whole = format!("Time (s),CH1 (V)\n{rows}");
        for (text, word) in [
            (whole.clone(), "nside the band of 100 V"),
            (whole.replace("CH1 (V)", "CH1 (A)"), "Not checked: CH1 is in A and V(out) is in V."),
            (whole.replace("CH1 (V)", "CH1"), "Not checked: CH1 has no unit in the file"),
            (whole.replace("Time (s)", "Time"), "does not say the unit of its time"),
            (whole.trim_end().to_string(), "no line break at its end"),
        ] {
            let file = dir.join("scope.csv");
            std::fs::write(&file, &text).unwrap();
            v.update(cx, |v, cx| v.add_capture(&file, cx));
            cx.run_until_parked();
            v.update(cx, |v, cx| {
                v.limits.band.update(cx, |i, cx| i.set("100 V", cx));
                v.limits.capture.as_mut().unwrap().trace = Some("V(out)".into());
                v.hold_capture(cx);
                let k = v.limits.capture.as_ref().unwrap();
                assert!(k.said.contains(word), "{word}: {}", k.said);
                assert_eq!(k.band.is_some(), word.starts_with("nside"), "{word}: {}", k.said);
            });
        }
        std::fs::remove_dir_all(&dir).ok();
    }
}

fn capitalised(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or_else(String::new, |f| f.to_uppercase().chain(c).collect())
}

#[cfg(test)]
mod behind_tests {
    use std::path::PathBuf;

    use quarter_kit::inputs::Moved;

    use super::*;

    fn read(t: &str) -> Result<Option<String>, String> {
        Ok(Some(t.into()))
    }

    /// The limits file is read when nothing typed would be lost, and never over what is typed and not saved.
    #[test]
    fn changed_limits_are_read_unless_something_typed_would_be_lost() {
        let name = "rc.limits.txt";
        let at = |disk, was, typed, other| settled_limits(name, disk, was, typed, other);
        let why = |t: Then<String>| match t {
            Then::Not(why) => why,
            t => panic!("{t:?}"),
        };
        assert_eq!(at(read("new\n"), Some("old\n"), "old\n", false), Then::Read("new\n".into()));
        assert_eq!(at(read("new\r\n"), Some("old\r\n"), "old\n", false), Then::Read("new\r\n".into()), "other line ends are the same text");
        assert_eq!(at(read("new"), None, "", false), Then::Read("new".into()), "a file that came where there was none");
        // Written again as it was, or with other line ends: the verdicts stand again.
        assert_eq!(at(read("old\r\n"), Some("old\n"), "old\n", false), Then::Same);
        assert_eq!(at(read("old\n"), Some("old\n"), "typed", false), Then::Same);
        let kept = why(at(read("new"), Some("old"), "typed", false));
        assert!(kept.starts_with("rc.limits.txt changed on disk.") && kept.contains("not saved"), "{kept}");
        assert!(why(at(read("new"), None, "typed", false)).contains("not saved"));
        // Somebody saved what is typed: nothing is lost by taking it.
        assert_eq!(at(read("typed"), Some("old"), "typed", false), Then::Read("typed".into()));
        // A Save found other limits there, and nothing was typed: they are read, also when the file is back as it was.
        assert_eq!(at(read("old"), Some("old"), "old", true), Then::Read("old".into()));
    }

    #[test]
    fn a_limits_file_that_is_gone_or_cannot_be_read_is_named() {
        let name = "rc.limits.txt";
        let gone = Then::Not("rc.limits.txt is no longer there.".to_string());
        assert_eq!(settled_limits(name, Ok(None), Some("old"), "old", false), gone);
        assert_eq!(settled_limits(name, Ok(None), Some("old"), "typed", false), gone);
        assert_eq!(settled_limits(name, Ok(None), None, "typed", true), gone);
        assert_eq!(settled_limits(name, Ok(None), None, "", false), Then::Same, "there never were limits");
        assert_eq!(settled_limits(name, Ok(None), Some(""), "", false), Then::Same, "an empty file holds no limits");
        assert_eq!(settled_limits(name, Err("no right".into()), Some("old"), "old", false), Then::Not("Could not read rc.limits.txt: no right.".into()));
    }

    /// The file went for a while and came back with other limits, as in a checkout. Nobody had typed, and the window said that somebody had.
    #[test]
    fn a_file_that_comes_back_is_read_when_nobody_typed() {
        let last = Some("old\r\n");
        let back = |typed: &str| settled_limits("rc.limits.txt", read("new"), known(None, last, typed), typed, false);
        assert_eq!(back("old\n"), Then::Read("new".into()));
        // Let go of with Don't save, the box is empty.
        assert_eq!(back(""), Then::Read("new".into()));
        assert!(matches!(back("typed"), Then::Not(why) if why.contains("not saved")));
        // Back as it was. While it is away, the box has the only copy.
        assert_eq!(settled_limits("rc.limits.txt", read("old\n"), known(None, last, "old\n"), "old\n", false), Then::Same);
        assert_eq!(settled_limits("rc.limits.txt", Ok(None), known(None, last, "old\n"), "old\n", false), Then::Not("rc.limits.txt is no longer there.".into()));
        // A file that was read since stands before the one that went.
        assert_eq!(known(Some("now"), last, "old\n"), Some("now"));
    }

    /// A capture was locked when it was read and free when the reason was looked up. It counted as a bad file and was not tried again.
    #[test]
    fn the_reading_itself_says_whether_a_capture_was_shut() {
        let failed = |kind: ErrorKind| capture_of(Err(std::io::Error::new(kind, "no")));
        assert_eq!(failed(ErrorKind::PermissionDenied).err(), Some(Unread::Shut("no".into())));
        // How Windows says that another program holds it has no kind of its own.
        assert_eq!(failed(ErrorKind::Other).err(), Some(Unread::Shut("no".into())));
        assert_eq!(failed(ErrorKind::InvalidData).err(), Some(Unread::Bad("no".into())), "too large stays too large");
        let table = "Time (s),CH1 (V)\n0,1\n0.001,1\n0.002,1\n";
        assert!(capture_of(Ok(table.into())).is_ok_and(|k| k.whole));
        assert!(capture_of(Ok(table.trim_end().into())).is_ok_and(|k| !k.whole), "it may be cut off");
    }

    #[test]
    fn a_drawing_with_model_files_is_known_by_its_commands() {
        let with = |text: &str, command| {
            let mut s = voltage::samples::SAMPLES.iter().find(|s| s.id == "rc").unwrap().sheet();
            s.items.push(Item::Text { at: (0, 0), text: text.into(), command, look: "Left 2".into() });
            names_files(&s)
        };
        assert!(with(".tran 5m\n.INCLUDE m.lib", true) && with(".lib \"my models.txt\"", true) && with(".inc m.txt", true));
        assert!(!with(".tran 5m", true) && !with("see .include m.lib", false));
    }

    #[test]
    fn a_changed_drawing_is_opened_again_only_when_all_is_saved() {
        let sheet = |id: &str| voltage::samples::SAMPLES.iter().find(|s| s.id == id).unwrap().sheet();
        let (saved, new) = (sheet("rc"), sheet("divider"));
        let at = |disk, cut, all_saved| settled_drawing("rc.asc", disk, &saved, cut, all_saved);
        assert_eq!(at(Ok(Some((saved.clone(), false))), false, true), Then::Same);
        assert_eq!(at(Ok(Some((saved.clone(), false))), false, false), Then::Same, "what is unsaved is no reason: the file is the same");
        assert_eq!(at(Ok(Some((new.clone(), false))), false, true), Then::Read(()));
        assert_eq!(at(Ok(Some((saved.clone(), true))), false, true), Then::Read(()), "the file lost its last line break");
        assert_eq!(at(Ok(Some((saved.clone(), false))), true, true), Then::Read(()), "the file is whole now");
        let Then::Not(why) = at(Ok(Some((new, false))), false, false) else { panic!("unsaved work was let go") };
        assert!(why.starts_with("rc.asc changed on disk.") && why.contains("not saved"), "{why}");
        assert_eq!(at(Ok(None), false, true), Then::Not("rc.asc is no longer there.".into()));
        assert_eq!(at(Err("it is not a file".into()), false, true), Then::Not("Could not read rc.asc: it is not a file.".into()));
    }

    #[test]
    fn a_file_that_is_not_there_is_told_from_one_that_cannot_be_read() {
        let dir = std::env::temp_dir().join(format!("voltage-ui-behind-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let no = dir.join("no-such-file");
        assert_eq!(text_on_disk(&no), Ok(None));
        assert!(matches!(sheet_on_disk(&no), Ok(None)));
        // A folder in the place of the file.
        assert!(text_on_disk(&dir).is_err() && sheet_on_disk(&dir).is_err());
        std::fs::remove_dir_all(&dir).ok();
    }

    /// A file that is being written takes the words at once and is not read. It is read once, when nobody writes it.
    #[test]
    fn a_file_is_due_once_and_only_when_neither_is_written() {
        let one = vec![(PathBuf::from("d/rc.limits.txt"), Moved::Changed)];
        let mut b = Behind::default();
        b.limits.note(Look::Same);
        assert_eq!((b.said(), b.ready()), (None, false));
        b.limits.note(Look::Moving(one.clone()));
        assert_eq!((b.said().as_deref(), b.ready()), (Some("rc.limits.txt changed on disk."), false));
        b.limits.note(Look::Moving(vec![]));
        b.limits.note(Look::Settled(vec![]));
        assert_eq!((b.said().as_deref(), b.ready()), (Some("rc.limits.txt changed on disk."), true), "as at first again, and not read yet");
        // The drawing is being written: the limits wait, so that half a drawing is not held against them.
        b.drawing.note(Look::Moving(vec![(PathBuf::from("d/rc.asc"), Moved::Gone)]));
        assert_eq!((b.said().as_deref(), b.ready()), (Some("rc.asc is no longer there. rc.limits.txt changed on disk."), false));
        b.drawing.note(Look::Settled(one));
        assert!(b.ready());
        assert_eq!((b.drawing.take_due(), b.drawing.take_due(), b.limits.take_due(), b.ready()), (true, false, true, false));
    }

    /// Excel, a sync or a virus scanner holds a file for a moment: it was asked once, and never again until it changed.
    #[test]
    fn a_file_that_cannot_be_opened_is_tried_at_each_look_and_told_once() {
        let mut b = Behind::default();
        b.limits.note(Look::Settled(vec![(PathBuf::from("d/rc.limits.txt"), Moved::Changed)]));
        for new in [true, false, false] {
            assert!(b.ready() && b.limits.take_due());
            assert_eq!(b.limits.refuse("Could not read rc.limits.txt: it is locked.".into(), true), new);
        }
        // Another reason is news.
        assert!(b.limits.take_due() && b.limits.refuse("Could not read rc.limits.txt: no right.".into(), true));
        // One that was opened and not understood waits until it changes.
        assert!(b.limits.take_due() && b.limits.refuse("rc.limits.txt is not text.".into(), false));
        assert_eq!((b.ready(), b.limits.take_due(), b.said().as_deref()), (false, false, Some("rc.limits.txt is not text.")));
        // Told again when it changed, also in the same words.
        b.limits.note(Look::Settled(vec![]));
        assert!(b.limits.take_due() && b.limits.refuse("rc.limits.txt is not text.".into(), false));
        // While the drawing is written, a locked limits file waits too.
        b.limits.shut("Could not read rc.limits.txt: it is locked.".into());
        b.drawing.note(Look::Moving(vec![]));
        assert!(!b.ready());
    }

    /// The only copy of the limits is in the box: that is said, also when the file was empty or never read.
    #[test]
    fn a_limits_file_that_went_is_never_the_same_as_what_is_typed() {
        for (was, typed) in [(None, "typed"), (Some(""), "typed"), (Some("old"), "old"), (Some("old"), "")] {
            assert_eq!(settled_limits("rc.limits.txt", Ok(None), was, typed, false), Then::Not("rc.limits.txt is no longer there.".into()), "{was:?} {typed}");
        }
    }

    fn place(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("voltage-ui-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_file_that_is_not_understood_is_told_from_one_that_is_shut() {
        let dir = place("unread");
        let file = dir.join("rc.asc");
        std::fs::write(&file, "not a drawing\n").unwrap();
        assert!(matches!(sheet_on_disk(&file), Err(Unread::Bad(_))));
        assert!(matches!(sheet_on_disk(&dir), Err(Unread::Shut(_))));
        std::fs::write(&file, "no numbers here\n").unwrap();
        assert!(matches!(capture_on_disk(&file), Err(Unread::Bad(_))));
        assert!(matches!(capture_on_disk(&dir.join("none.csv")), Err(Unread::Shut(_))));
        std::fs::remove_dir_all(&dir).ok();
    }

    /// The PASS was of the model as it was, and nothing looked at the model file.
    #[test]
    fn a_model_that_is_not_as_the_run_read_it_is_due() {
        let dir = place("models");
        let (a, b) = (dir.join("a.lib"), dir.join("b.lib"));
        std::fs::write(&a, "one").unwrap();
        std::fs::write(&b, "two").unwrap();
        let read = |text: &[(&PathBuf, &str)]| text.iter().map(|(f, t)| ((*f).clone(), quarter_report::sha256(t.as_bytes()))).collect::<Vec<_>>();
        let of = |m: Models| Behind { models: m, ..Behind::default() };
        let mut same = of(Models::of(&read(&[(&a, "one"), (&b, "two")]), vec![], false));
        assert_eq!((same.said(), same.ready()), (None, false));
        // Changed after the run.
        std::fs::write(&b, "two and more").unwrap();
        same.models.watched.look(true);
        assert_eq!((same.answer_said().as_deref(), same.said().as_deref(), same.ready()), (Some("b.lib changed on disk."), Some("b.lib changed on disk."), true));
        // Changed while the run went on: the stamp is of the new file, and what was read is not.
        let during = of(Models::of(&read(&[(&a, "one"), (&b, "two")]), vec![], false));
        assert_eq!((during.said().as_deref(), during.ready()), (Some("b.lib changed on disk."), true));
        // Gone. The run that did not find it still looks for it, and sees it come back.
        std::fs::remove_file(&b).unwrap();
        let mut lost = of(Models::of(&read(&[(&a, "one")]), vec![a.clone(), b.clone()], true));
        assert_eq!((lost.said(), lost.ready(), lost.models.files()), (None, false, vec![a.clone(), b.clone()]));
        std::fs::write(&b, "two").unwrap();
        lost.models.watched.look(true);
        assert!(lost.ready());
        // A file that the drawing names no more is not looked for, else each run would ask for the next one.
        assert_eq!(Models::of(&read(&[(&a, "one")]), vec![a.clone(), b.clone()], true).files(), vec![a.clone()]);
        std::fs::remove_file(&b).unwrap();
        assert_eq!(Models::of(&read(&[(&a, "one")]), vec![b], false).files(), vec![a]);
        std::fs::remove_dir_all(&dir).ok();
    }

    /// The dialog for a name stood open while another program wrote the limits, and the old PASS was saved.
    #[test]
    fn what_moved_while_a_dialog_was_open_is_named() {
        let dir = place("dialog");
        let f = dir.join("rc.asc");
        std::fs::write(&f, "one").unwrap();
        let b = Behind::of(&f);
        let (mut all, mut answer) = (b.as_seen(true), b.as_seen(false));
        assert_eq!((moved_since(&mut all), moved_since(&mut answer)), (None, None));
        std::fs::write(sim_check::beside(&f), "V(out) max <= 1 V\n").unwrap();
        assert_eq!((moved_since(&mut all).as_deref(), moved_since(&mut answer)), (Some("rc.limits.txt changed on disk."), None), "the curves are of no limit");
        std::fs::write(&f, "one and two").unwrap();
        assert_eq!(moved_since(&mut answer).as_deref(), Some("rc.asc changed on disk."));
        std::fs::remove_dir_all(&dir).ok();
    }

    /// A capture that was saved anew: the channel that was picked stays, wherever it stands in the file now.
    #[test]
    fn a_capture_is_read_again_with_the_channel_that_was_picked() {
        let read = |t: &str| voltage::scope::read_table_text(t).unwrap().0;
        let mut k = Captured { name: "scope.csv".into(), path: PathBuf::new(), watched: Watched::default(), turn: (1, 0), time: vec![], channels: vec![], channel: 1, trace: None, untimed: None, cut: false, torn: None, band: None, said: String::new() };
        k.take(read("Time (s),CH1 (V),CH2 (V)\n0,1,2\n0.001,1,2\n0.002,1,2\n"));
        k.watched.said = Some("scope.csv changed on disk.".into());
        assert_eq!(k.take_again(Ok(Some(read("Time (s),CH2 (V)\n0,7\n0.001,7\n0.002,7\n")))), (Some("scope.csv changed on disk and was read again.".into()), true));
        assert_eq!((k.channel, k.channels[0].2.as_slice(), k.watched.said.as_deref()), (0, [7., 7., 7.].as_slice(), None));
        // What cannot be taken says why, and the band says nothing.
        assert!(!k.take_again(Ok(Some(read("Time (s),CH3 (V)\n0,7\n0.001,7\n0.002,7\n")))).1);
        assert_eq!((k.watched.said.as_deref(), k.watched.wait), (Some("scope.csv has no channel CH2 any more. Add the capture again."), Wait::Nothing));
        assert_eq!(k.take_again(Ok(None)), (Some("scope.csv is no longer there.".into()), false));
        assert_eq!(k.take_again(Err(Unread::Shut("it is locked".into()))), (Some("Could not read scope.csv: it is locked.".into()), false));
        assert_eq!(k.watched.wait, Wait::Again);
        assert_eq!(k.take_again(Err(Unread::Shut("it is locked".into()))), (None, false), "told once");
    }
}
