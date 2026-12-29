//! The page of a digital design: its tests and what each came to, the source, the waves of the last run, and what the
//! simulator said in plain words. A dump of waves or a capture of a logic analyser opens here too, without a design.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use gpui::{AnyElement, Context, Div, Entity, FontWeight, PathPromptOptions, Role, ScrollHandle, SharedString, Stateful, div, point, prelude::*, px, relative};
use quarter_chip::{Design, Language, Note, Outcome, SynthResult, Synthesis, Target, Tools, Verdict, language};
use quarter_kit::FollowsFocus;
use quarter_kit::area::{Area, AreaEvent, Offer, Tongue};
use quarter_kit::disk::OnDisk;
use quarter_kit::drafts::{Work, said};
use quarter_kit::input::{Input, InputEvent};
use quarter_kit::waves::{Lane, WaveEvent, WaveView};
use quarter_kit::report::{As, keep};
use quarter_kit::{Kind, button, c, icon, icon_button, small_title};
use quarter_wave::decode::{self, Parity, Word};
use quarter_wave::{Radix, Waves, time};
use voltage::Answers;

use crate::state::Volt;

/// No fault: a table that is a scope's capture goes to the page of captures.
const SCOPE: &str = "a scope capture";
const PARTS: &str = "is a parts list, and this window does not open parts lists. The voltage command line shows what changed between two: voltage compare old.csv new.csv";

/// What waits for the answer to the question of trust.
#[derive(Clone, Copy)]
enum Wanted {
    Tests { all: bool },
    Synthesis,
}

/// Whether the person said that the project in this folder may run its own programs. Without a list, nothing may.
fn trusted(answers: Option<&Answers>, root: &Path) -> bool {
    answers.and_then(|a| a.answer(root)) == Some(true)
}

/// Said in the window while the folder is not trusted: the simulator reads every file that a design names.
const NOT_LOOKED: &str = "Mistakes are not looked for until you trust this folder, because the simulator compiles its files. Press F5 and choose \"Trust and run\".";

/// A test that goes on longer than this is ended.
const LIMIT: Duration = Duration::from_secs(60);
/// Synthesis that goes on longer than this is ended.
const SYNTH_LIMIT: Duration = Duration::from_secs(300);

struct Open {
    disk: OnDisk,
    area: Entity<Area>,
    dirty: bool,
    /// The text of the file as it was read or saved last.
    base: String,
}

pub struct Chip {
    pub title: String,
    pub root: PathBuf,
    design: Arc<Design>,
    tools: Arc<Tools>,
    file: Option<Open>,
    scroll: ScrollHandle,
    /// What each test came to, with the sum of the design that it ran on: after a change it says nothing about the new one.
    results: HashMap<String, (Outcome, u64)>,
    /// The test that is looked at.
    test: Option<String>,
    queue: Vec<String>,
    running: Option<String>,
    stop: Arc<AtomicBool>,
    view: Option<Entity<WaveView>>,
    /// The last run but one of a test, to see what changed.
    before: HashMap<String, Arc<Waves>>,
    differs: HashMap<String, Vec<(String, f64)>>,
    find: Entity<Input>,
    unfolded: Vec<usize>,
    /// The kind of bus that is being put together, and the signals picked for it.
    bus: Option<(Bus, Vec<usize>)>,
    /// The mode of SPI, when it is not to be found from the lines.
    spi: Option<u8>,
    /// The design for the list that the editor offers while somebody types.
    shared: Arc<Mutex<Arc<Design>>>,
    /// What the simulator says of the text in the editor, also before it is saved. None while nobody looked yet.
    live: Option<Vec<Note>>,
    /// The simulator was not asked, because the folder is not trusted.
    unasked: bool,
    /// Counts what was typed, so that only the last look counts.
    looked: u64,
    looking: Arc<AtomicBool>,
    /// What the last synthesis came to, with the sum of the design that it ran on.
    pub synth: Option<(Synthesis, u64)>,
    target: Target,
    synthing: bool,
    synth_stop: Arc<AtomicBool>,
    /// The Synthesis tab is in front.
    on_synth: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Bus {
    Uart,
    I2c,
    Spi,
    Can,
}

impl Bus {
    const ALL: [(Bus, &'static str, &'static [&'static str]); 4] = [
        (Bus::Uart, "UART", &["the line"]),
        (Bus::I2c, "I2C", &["SCL, the clock", "SDA, the data"]),
        (Bus::Spi, "SPI", &["the clock", "the data out", "the select"]),
        (Bus::Can, "CAN", &["the line of the receiver"]),
    ];

    fn facts(self) -> (&'static str, &'static [&'static str]) {
        Self::ALL.iter().find(|b| b.0 == self).map_or(("", &[]), |b| (b.1, b.2))
    }
}

fn face(v: Option<Verdict>) -> (&'static str, &'static str) {
    match v {
        None => ("clock", "not run yet"),
        Some(Verdict::Passed) => ("circle-check", "passed"),
        Some(Verdict::Failed) => ("circle-x", "failed"),
        Some(Verdict::Silent) => ("info", "ran, and checked nothing"),
        Some(Verdict::Broken) => ("circle-x", "does not build"),
        Some(Verdict::Endless) => ("clock", "never came to an end"),
        Some(Verdict::Full) => ("circle-x", "wrote too many waves"),
        Some(Verdict::Stopped) => ("square", "stopped"),
        Some(Verdict::Missing) => ("download", "no simulator here"),
    }
}

fn tongue(p: &Path) -> Tongue {
    match language(p) { Some(Language::Vhdl) => Tongue::Vhdl, Some(Language::Verilog) => Tongue::Verilog, None => Tongue::Plain }
}

/// The folder of the whole design that a file belongs to: where its repository begins, or the one above "rtl".
fn top(f: &Path) -> PathBuf {
    let here = f.parent().unwrap_or(Path::new("."));
    if let Some(d) = here.ancestors().find(|d| d.join(".git").exists()) {
        return d.into();
    }
    let part = here.file_name().and_then(|n| n.to_str()).is_some_and(|n| ["rtl", "src", "hdl", "test", "tests", "tb", "sim", "verilog"].contains(&n.to_lowercase().as_str()));
    if part { here.parent().unwrap_or(here) } else { here }.into()
}

/// Where the runs of a design put what they make: outside of the design.
fn workshop(root: &Path, test: &str) -> PathBuf {
    let mut h = DefaultHasher::new();
    root.hash(&mut h);
    // The folder for passing things on Linux belongs to everybody on that computer, so there it is the person's own.
    let home = || std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from).filter(|p| p.is_absolute()).or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")));
    let place = if cfg!(target_os = "linux") { home() } else { None }.unwrap_or_else(std::env::temp_dir);
    place.join("quarter-voltage").join(format!("{:016x}", h.finish())).join(test)
}

fn went_wrong(v: Verdict) -> bool {
    matches!(v, Verdict::Failed | Verdict::Broken | Verdict::Endless | Verdict::Full)
}

/// What is shown of a run at first: the signals of the test itself, the clock and the reset before the others.
fn first(w: &Waves) -> Vec<Lane> {
    let scope = w.scopes.iter().position(|s| s.parent.is_none() && s.name != "quarter_waves").unwrap_or(0);
    let mut v: Vec<usize> = (0..w.signals.len()).filter(|i| w.signals[*i].scope == scope && !matches!(w.signals[*i].kind.as_str(), "parameter" | "integer" | "event")).collect();
    let rank = |i: usize| { let n = w.signals[i].name.to_lowercase(); if n.contains("clk") || n.contains("clock") { 0 } else if n.starts_with("rst") || n.starts_with("reset") || n.starts_with("nrst") { 1 } else { 2 } };
    v.sort_by_key(|i| (rank(*i), *i));
    v.into_iter().take(16).map(|signal| Lane::Signal { signal, radix: Radix::Hex, analog: w.track(signal).is_real() }).collect()
}

impl Chip {
    pub fn dress(&self, t: &quarter_shell::theme::Theme, cx: &mut Context<Volt>) {
        self.find.update(cx, |i, _| i.theme = t.clone());
        if let Some(f) = &self.file {
            f.area.update(cx, |a, cx| {
                a.theme = t.clone();
                cx.notify();
            });
        }
        if let Some(v) = &self.view {
            v.update(cx, |v, cx| {
                v.theme = t.clone();
                cx.notify();
            });
        }
    }

    pub fn dirty(&self) -> bool {
        self.file.as_ref().is_some_and(|f| f.dirty)
    }

    /// The text of a design file that is not saved.
    pub fn work(&self, cx: &gpui::App) -> Option<Work> {
        let o = self.file.as_ref().filter(|o| o.dirty)?;
        Some(Work { file: o.disk.path.clone(), text: o.area.read(cx).text().to_string(), was: o.base.clone() })
    }

    fn take_design(&mut self, d: Design) {
        self.design = Arc::new(d);
        *self.shared.lock().unwrap_or_else(|e| e.into_inner()) = self.design.clone();
    }

    /// What a test came to, and whether that still holds for the design as it is now.
    fn result(&self, test: &str) -> Option<(&Outcome, bool)> {
        self.results.get(test).map(|(o, of)| (o, *of == self.design.sum && !self.dirty()))
    }
}

/// The table of a logic analyser. A parts list and a scope's file have the same ending: which one it is, the top of the file
/// says, so that a long capture is not read here only to be sent on. It is split as the bench splits it, with decimal commas.
fn read_table(path: &Path) -> Result<Waves, String> {
    let top = first_lines(path).unwrap_or_default();
    let rows = voltage::csv::read_table(&top);
    let other = || if voltage::bom::looks_like_bom(&voltage::csv::read_text(&top)) { Some(PARTS) } else { voltage::scope::looks_like_capture(&rows).then_some(SCOPE) };
    if let Some(what) = other().filter(|_| !only_0_and_1(&rows)) {
        return Err(what.into());
    }
    let text = quarter_report::read_text(path, voltage::csv::LARGEST_CAPTURE).map_err(|e| e.to_string())?;
    Waves::table(&text).map_err(|e| other().map_or(e, String::from))
}

/// The whole lines in the first 64 KB of a file.
fn first_lines(path: &Path) -> std::io::Result<String> {
    use std::io::Read;
    const MOST: u64 = 1 << 16;
    let mut all = vec![];
    std::fs::File::open(path)?.take(MOST).read_to_end(&mut all)?;
    if all.len() as u64 == MOST {
        all.truncate(all.iter().rposition(|b| *b == b'\n').map_or(all.len(), |i| i + 1));
    }
    Ok(String::from_utf8_lossy(&all).into_owned())
}

/// Rows that begin with a time and have 0, 1, x or z in every other cell that is not empty, and in at least one. A capture with its
/// time only in the head has one voltage in a row and empty cells behind it: that is no table of 0 and 1.
fn only_0_and_1(rows: &[Vec<String>]) -> bool {
    let mut some = false;
    for c in rows.iter().filter(|r| r.first().is_some_and(|t| t.trim().parse::<f64>().is_ok())).flat_map(|r| &r[1..]) {
        match c.trim() {
            "" => {}
            "0" | "1" | "x" | "z" => some = true,
            _ => return false,
        }
    }
    some
}

impl Volt {
    pub fn is_design(f: &Path) -> bool {
        language(f).is_some() || f.extension().is_some_and(|e| e.eq_ignore_ascii_case("vcd")) || f.is_dir()
    }

    fn fresh_chip(&mut self, title: String, root: PathBuf, design: Design, tools: Tools, cx: &mut Context<Self>) {
        self.touched();
        // What is opened is shown, and not behind the captures page (gate blocker 6, trigger B).
        self.captures = None;
        let theme = self.theme.clone();
        let find = cx.new(|cx| Input::new("Find a signal", theme, cx));
        cx.subscribe(&find, |_, _, e, cx| if matches!(e, InputEvent::Changed) { cx.notify() }).detach();
        if let Some(old) = &self.chip {
            old.looking.store(true, Ordering::Relaxed);
            old.stop.store(true, Ordering::Relaxed);
        }
        let design = Arc::new(design);
        self.chip = Some(Chip { shared: Arc::new(Mutex::new(design.clone())), live: None, unasked: false, looked: 0, looking: Arc::default(), title, root, test: design.tests.first().map(|t| t.name.clone()), design, tools: Arc::new(tools), file: None, scroll: ScrollHandle::new(), results: HashMap::new(), queue: vec![], running: None, stop: Arc::default(), view: None, before: HashMap::new(), differs: HashMap::new(), find, unfolded: vec![], bus: None, spi: None, synth: None, target: Target::Generic, synthing: false, synth_stop: Arc::default(), on_synth: false });
        (self.home, self.bench, self.sums, self.notice) = (false, None, None, None);
        cx.notify();
    }

    /// Opens a file of a design with everything around it, a folder, or a file of waves.
    pub fn open_design(&mut self, f: &Path, cx: &mut Context<Self>) {
        let again = f.to_path_buf();
        if self.ask_before_leaving(cx, move |s, cx| s.open_design(&again, cx)) {
            return;
        }
        if !self.may_leave(cx) {
            return;
        }
        let name = f.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let path = f.to_path_buf();
        self.opened += 1;
        let (opened, captures) = (self.opened, self.captures_opened);
        if language(f).is_none() && !f.is_dir() {
            let work = cx.background_spawn(async move {
                let w = if crate::captures::is_table(&path) { read_table(&path) } else { read_waves(&path) };
                w.map(|w| (path.clone(), w)).map_err(|e| (path, e))
            });
            cx.spawn(async move |this, cx| {
                let out = work.await;
                this.update(cx, |s, cx| match out {
                    _ if (s.opened, s.captures_opened) != (opened, captures) => {}
                    // Something may have been typed while it was read.
                    Ok(_) if !s.may_leave(cx) => {}
                    Ok((path, w)) => {
                        s.remember(&path);
                        s.fresh_chip(name, path.parent().unwrap_or(Path::new(".")).into(), Design::default(), Tools::default(), cx);
                        s.show_waves(Arc::new(w), cx);
                    }
                    Err((path, e)) if e == SCOPE => {
                        if s.may_leave(cx) {
                            s.open_captures(&path, cx);
                        }
                    }
                    Err((_, e)) => s.say(if e == PARTS { format!("{name} {e}") } else { format!("{name} was not opened: {e}.") }, false, cx),
                })
                .ok();
            })
            .detach();
            return;
        }
        let work = cx.background_spawn(async move {
            let root = if path.is_dir() { path.clone() } else { top(&path) };
            let d = Design::folder(&root);
            (path, root, d, Tools::find())
        });
        cx.spawn(async move |this, cx| {
            let (path, root, d, tools) = work.await;
            this.update(cx, |s, cx| {
                if (s.opened, s.captures_opened) != (opened, captures) {
                    return;
                }
                if d.modules.is_empty() {
                    return s.say(format!("There is no Verilog and no VHDL in {}.", root.display()), false, cx);
                }
                if !s.may_leave(cx) {
                    return;
                }
                s.remember(&path);
                let title = root.file_name().unwrap_or_default().to_string_lossy().into_owned();
                let file = if path.is_dir() { d.tests.first().map(|t| t.file.clone()).or(d.modules.first().map(|m| m.file.clone())) } else { Some(path.clone()) };
                let test = d.tests.iter().find(|t| t.file == path).map(|t| t.name.clone());
                s.fresh_chip(title, root, d, tools, cx);
                if let (Some(k), Some(t)) = (&mut s.chip, test) {
                    k.test = Some(t);
                }
                if let Some(f) = file {
                    s.chip_file(&f, 1, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    pub fn ask_design(&mut self, fresh: bool, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions { files: false, directories: true, multiple: false, prompt: Some(if fresh { "Begin here" } else { "Open" }.into()) });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(p))) = rx.await else { return };
            let Some(mut dir) = p.into_iter().next() else { return };
            this.update(cx, |s, cx| {
                if fresh {
                    // Never into a folder that has something in it.
                    if std::fs::read_dir(&dir).is_ok_and(|mut d| d.next().is_some()) {
                        dir = (1..).map(|n| dir.join(if n == 1 { "chip".into() } else { format!("chip-{n}") })).find(|d| !d.exists()).unwrap_or(dir.clone());
                    }
                    if let Err(e) = quarter_chip::start(&dir) {
                        return s.say(format!("It was not made: {e}."), false, cx);
                    }
                }
                s.open_design(&dir, cx);
            })
            .ok();
        })
        .detach();
    }

    /// Puts a file of the design into the editor, at a line.
    fn chip_file(&mut self, f: &Path, line: usize, cx: &mut Context<Self>) {
        // Going to a line of the file that is open changes nothing in it. Another one takes its place, so it is saved.
        let there = self.chip.as_ref().and_then(|k| k.file.as_ref()).is_some_and(|o| o.disk.path == f);
        if !there && !self.save_chip(cx) {
            return;
        }
        let theme = self.theme.clone();
        let Some(k) = &mut self.chip else { return };
        if !there {
            let (disk, text) = match OnDisk::read(f) {
                Ok(o) => o,
                Err(e) => { let e = format!("{} was not opened: {e}.", f.display()); return self.say(e, false, cx) }
            };
            let area = cx.new(|cx| Area::new(&text, "", tongue(f), theme, cx));
            let (design, file) = (k.shared.clone(), f.to_path_buf());
            area.update(cx, |a, _| a.offers = Some(Rc::new(move |text, at, asked| {
                let d = design.lock().unwrap_or_else(|e| e.into_inner()).clone();
                quarter_chip::offers(&d, &file, text, at, asked).into_iter().map(|o| Offer { name: o.name, about: o.about, from: o.from, put: o.put, cursor: o.cursor }).collect()
            })));
            cx.subscribe(&area, |s: &mut Self, _, e, cx| match e {
                AreaEvent::Changed => {
                    if let Some(o) = s.chip.as_mut().and_then(|k| k.file.as_mut()) {
                        o.dirty = true;
                    }
                    s.touched();
                    s.look_while_typing(700, cx);
                    cx.notify();
                }
                AreaEvent::Run => s.run_chip(false, cx),
            })
            .detach();
            let foreign = disk.foreign;
            k.file = Some(Open { disk, area, dirty: false, base: text.clone() });
            k.live = None;
            if let Some(d) = self.drafts.find(f, &text)
                && let Some(o) = &mut k.file
            {
                o.area.update(cx, |a, cx| a.set(&d.text, cx));
                o.dirty = true;
                if d.moved_on {
                    o.disk.behind();
                }
                self.notice = Some(said(&f.file_name().unwrap_or_default().to_string_lossy(), d.moved_on));
            }
            if foreign {
                self.say("This file is not written as UTF-8. It is shown here, and cannot be saved here.", false, cx);
            }
        }
        if !there {
            self.look_while_typing(50, cx);
        }
        let Some(k) = &mut self.chip else { return };
        if let Some(o) = &k.file
            && (line > 1 || !there)
        {
            o.area.update(cx, |a, cx| if line > 1 { a.line(line, cx) });
            k.scroll.set_offset(point(px(0.), px(-(line as f32 - 6.).max(0.) * 20.)));
        }
        cx.notify();
    }

    /// Asks the simulator about the text in the editor, once nothing was typed for a moment.
    fn look_while_typing(&mut self, wait: u64, cx: &mut Context<Self>) {
        let Some(k) = &mut self.chip else { return };
        k.looked += 1;
        let at = k.looked;
        // One that still runs was asked about an older text.
        k.looking.store(true, Ordering::Relaxed);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(wait)).await;
            let work = this.update(cx, |s, cx| {
                let k = s.chip.as_mut().filter(|k| k.looked == at)?;
                let o = k.file.as_ref()?;
                k.looking = Arc::default();
                let (d, f, text, tools, out, stop) = (k.design.clone(), o.disk.path.clone(), o.area.read(cx).text().to_string(), k.tools.clone(), workshop(&k.root, ".typing"), k.looking.clone());
                let (file, root) = (f.clone(), k.root.clone());
                // Compiling runs nothing of the folder, but the compiler reads what the files name, also outside of it:
                // not before the person said yes. None stands for "not asked".
                Some((file, cx.background_spawn(async move { trusted(Answers::mine().as_ref(), &root).then(|| quarter_chip::check(&d, &f, &text, &tools, &out, &stop)) })))
            });
            let Ok(Some((file, work))) = work else { return };
            let said = work.await;
            this.update(cx, |s, cx| {
                // Another design may have been opened meanwhile, which counts from the beginning.
                if let Some(k) = s.chip.as_mut().filter(|k| k.looked == at && k.file.as_ref().is_some_and(|o| o.disk.path == file)) {
                    (k.unasked, k.live) = (said.is_none(), said.flatten());
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// Saves the file in the editor, and reads the design again. False when it did not work.
    pub fn save_chip(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(k) = &mut self.chip else { return true };
        let Some(o) = k.file.as_mut().filter(|o| o.dirty) else { return true };
        let text = o.area.read(cx).text().to_string();
        if let Err(e) = o.disk.write(&text) {
            self.say(format!("{e}."), false, cx);
            return false;
        }
        o.dirty = false;
        self.drafts.done(&o.disk.path);
        o.base = text;
        self.look_at_design(cx);
        cx.notify();
        true
    }

    /// Reads the design again, away from the window: somebody else may have changed it, such as an agent. The file in
    /// the editor is taken over too, when nothing was typed in it that could be lost.
    pub fn look_at_design(&mut self, cx: &mut Context<Self>) {
        let Some(k) = self.chip.as_mut().filter(|k| !k.design.modules.is_empty()) else { return };
        if let Some(o) = k.file.as_mut().filter(|o| !o.dirty && o.disk.changed())
            && let Ok((disk, text)) = OnDisk::read(&o.disk.path)
        {
            o.disk = disk;
            o.area.update(cx, |a, cx| if a.text() != text { a.load(&text, cx) });
            o.base = text;
            self.look_while_typing(50, cx);
        }
        let Some(k) = &self.chip else { return };
        let root = k.root.clone();
        let same = root.clone();
        let work = cx.background_spawn(async move { Design::folder(&root) });
        cx.spawn(async move |this, cx| {
            let d = work.await;
            this.update(cx, |s, cx| {
                let Some(k) = s.chip.as_mut().filter(|k| k.root == same) else { return };
                if k.test.as_ref().is_none_or(|t| !d.tests.iter().any(|x| x.name == *t)) {
                    k.test = d.tests.first().map(|t| t.name.clone());
                }
                if *k.design != d {
                    k.take_design(d);
                    // A port that was added there is none too many here any more.
                    s.look_while_typing(50, cx);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Runs the test that is picked, or all of them one after the other.
    pub fn run_chip(&mut self, all: bool, cx: &mut Context<Self>) {
        if !self.save_chip(cx) {
            return;
        }
        // A testbench runs as a program of this person: it opens, writes and, with some simulators, starts what it likes.
        let Some(root) = self.chip.as_ref().map(|k| k.root.clone()) else { return };
        if !trusted(Answers::mine().as_ref(), &root) {
            return self.ask_to_trust(root, Wanted::Tests { all }, cx);
        }
        let Some(k) = &mut self.chip else { return };
        let want: Vec<String> = if all { k.design.tests.iter().map(|t| t.name.clone()).collect() } else { k.test.iter().cloned().collect() };
        if want.is_empty() {
            return self.say("There is no test here. A test is a module without ports that begins by itself, with an \"initial\" block.", false, cx);
        }
        for t in want {
            if k.running.as_ref() != Some(&t) && !k.queue.contains(&t) {
                k.queue.push(t);
            }
        }
        self.next_test(cx);
    }

    /// The question before the first run in a folder. Cancel runs nothing, and Enter is Cancel.
    fn ask_to_trust(&mut self, root: PathBuf, wanted: Wanted, cx: &mut Context<Self>) {
        let me = cx.entity().downgrade();
        let project = Answers::project(&root).map(quarter_report::place::plain).unwrap_or_else(|| root.clone());
        let (title, why) = match wanted {
            Wanted::Tests { .. } => ("Run the testbench of this folder?", "A testbench is a program: it can read and write your files."),
            Wanted::Synthesis => ("Synthesize the design of this folder?", "Yosys reads the files that the design names."),
        };
        let text = format!("{why} Trust {} only if you know where it came from.", project.display());
        cx.defer(move |cx| {
            if let Some(h) = cx.windows().first().copied() {
                h.update(cx, |_, w, _| {
                    quarter_kit::ask::risky(w, title, text, "Trust and run", move |_, cx| _ = me.update(cx, |s, cx| s.trust_and_run(&root, wanted, cx)))
                })
                .ok();
            }
        });
    }

    fn trust_and_run(&mut self, root: &Path, wanted: Wanted, cx: &mut Context<Self>) {
        // Another folder may have been opened while the question stood.
        if self.chip.as_ref().is_none_or(|k| k.root != root) {
            return;
        }
        let kept = Answers::mine().ok_or_else(|| "Your settings folder is not known, so trust cannot be kept. Nothing was run.".to_string()).and_then(|a| a.say(root, true));
        match kept {
            Ok(()) => {
                // What waited for the yes is looked at now.
                self.look_while_typing(50, cx);
                match wanted {
                    Wanted::Tests { all } => self.run_chip(all, cx),
                    Wanted::Synthesis => self.run_synth(cx),
                }
            }
            Err(e) => self.say(e, false, cx),
        }
    }

    pub fn stop_chip(&mut self, cx: &mut Context<Self>) {
        if let Some(k) = &mut self.chip {
            k.queue.clear();
            k.stop.store(true, Ordering::Relaxed);
            k.synth_stop.store(true, Ordering::Relaxed);
        }
        cx.notify();
    }

    fn next_test(&mut self, cx: &mut Context<Self>) {
        let Some(k) = &mut self.chip else { return };
        if k.running.is_some() || k.queue.is_empty() {
            return cx.notify();
        }
        let name = k.queue.remove(0);
        (k.running, k.stop) = (Some(name.clone()), Arc::default());
        let (tools, stop, root, out) = (k.tools.clone(), k.stop.clone(), k.root.clone(), workshop(&k.root, &name));
        let (same, wanted, old) = (root.clone(), name.clone(), k.before.get(&name).cloned());
        let work = cx.background_spawn(async move {
            // The files as they are now, and not as they were when the folder was opened.
            let d = Design::folder(&root);
            let test = d.tests.iter().find(|t| t.name == wanted)?;
            let o = quarter_chip::run(&d, test, &root, &tools, &out, LIMIT, &stop);
            let w = o.dump.as_ref().map(|f| read_waves(f).map(|w| {
                let differs = old.map(|o| w.parts_from(&o)).unwrap_or_default();
                (Arc::new(w), differs)
            }));
            Some((o, w, d))
        });
        cx.spawn(async move |this, cx| {
            let out = work.await;
            this.update(cx, |s, cx| {
                let Some(k) = s.chip.as_mut().filter(|k| k.root == same && k.running.as_ref() == Some(&name)) else { return };
                k.running = None;
                let Some((o, w, d)) = out else {
                    s.say(format!("{name} is not in this folder any more."), false, cx);
                    s.look_at_design(cx);
                    return s.next_test(cx);
                };
                let (bad, of) = (went_wrong(o.verdict), d.sum);
                if *k.design != d {
                    k.take_design(d);
                }
                // The first one that went wrong is the one to look at.
                if bad && k.queue.iter().chain(&k.test).any(|t| *t != name) && !k.test.as_ref().and_then(|t| k.result(t)).is_some_and(|r| went_wrong(r.0.verdict) && r.1) {
                    k.test = Some(name.clone());
                }
                let looked = k.test.as_ref() == Some(&name);
                k.results.insert(name.clone(), (o, of));
                k.differs.remove(&name);
                if let Some(w) = w {
                    match w {
                        Ok((w, differs)) => {
                            k.before.insert(name.clone(), w.clone());
                            k.differs.insert(name.clone(), differs);
                            if looked {
                                s.show_waves(w, cx);
                            }
                        }
                        Err(e) => s.say(format!("The waves could not be read: {e}."), false, cx),
                    }
                }
                s.next_test(cx);
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn pick_test(&mut self, name: &str, cx: &mut Context<Self>) {
        let Some(k) = &mut self.chip else { return };
        k.test = Some(name.into());
        let w = k.before.get(name).cloned();
        let at = k.design.tests.iter().find(|t| t.name == name).map(|t| (t.file.clone(), t.line));
        if let Some((f, line)) = at {
            self.chip_file(&f, line, cx);
        }
        match w {
            Some(w) => self.show_waves(w, cx),
            None => if let Some(k) = &mut self.chip { k.view = None },
        }
        cx.notify();
    }

    fn show_waves(&mut self, w: Arc<Waves>, cx: &mut Context<Self>) {
        let theme = self.theme.clone();
        let Some(k) = &mut self.chip else { return };
        // Signals picked for a bus are of the waves that were in front.
        k.bus = None;
        let same = k.view.as_ref().is_some_and(|v| { let o = v.read(cx); o.waves.scopes.first().map(|s| &s.name) == w.scopes.first().map(|s| &s.name) });
        match k.view.clone().filter(|_| same) {
            Some(v) => v.update(cx, |v, cx| v.show(w, cx)),
            None => {
                let lanes = first(&w);
                k.unfolded = (0..w.scopes.len()).filter(|i| w.scopes[*i].parent.is_none()).collect();
                let v = cx.new(|_| { let mut v = WaveView::new(theme, w); v.lanes = lanes; v });
                cx.subscribe(&v, |_, _, _: &WaveEvent, cx| cx.notify()).detach();
                k.view = Some(v);
            }
        }
        cx.notify();
    }

    fn change_lane(&mut self, cx: &mut Context<Self>, f: impl Fn(&mut Radix, &mut bool)) {
        let Some(v) = self.chip.as_ref().and_then(|k| k.view.clone()) else { return };
        v.update(cx, |v, cx| {
            if let Some(Lane::Signal { radix, analog, .. }) = v.picked.and_then(|i| v.lanes.get_mut(i)) {
                f(radix, analog);
            }
            cx.notify();
        });
        cx.notify();
    }

    /// Takes a signal for the bus that is being put together. With the last one it is read.
    fn bus_signal(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(k) = &mut self.chip else { return };
        let (Some((bus, got)), Some(v)) = (&mut k.bus, &k.view) else { return };
        got.push(i);
        if got.len() < bus.facts().1.len() {
            return cx.notify();
        }
        let (bus, got) = (*bus, std::mem::take(got));
        let w = v.read(cx).waves.clone();
        let t = |n: usize| w.track(got[n]);
        let mode = if bus == Bus::Spi { k.spi.unwrap_or_else(|| decode::spi_mode(t(0), t(1), Some(t(2)))) } else { 0 };
        let words: Result<Vec<Word>, &str> = match bus {
            Bus::Uart => decode::bit_length(t(0), w.step).map(|b| {
                // A line that rests low is written upside down.
                let low = t(0).bit(0, 0) == 0 && t(0).len() > 2;
                decode::uart(t(0), b, 8, Parity::None, low, w.end)
            }).ok_or("There is too little on that line to find its speed"),
            Bus::I2c => Ok(decode::i2c(t(0), t(1))),
            Bus::Spi => Ok(decode::spi(t(0), t(1), None, Some(t(2)), mode, false).into_iter().map(|x| x.0).collect()),
            Bus::Can => decode::bit_length(t(0), w.step).map(|b| decode::can(t(0), b)).ok_or("There is too little on that line to find its speed"),
        };
        k.bus = None;
        match words {
            Ok(x) if x.is_empty() => self.say(format!("Nothing was said on it that reads as {}. Are these the right signals?", bus.facts().0), false, cx),
            Ok(x) => {
                let wrong = x.iter().filter(|w| w.wrong.is_some()).count();
                let kind = if bus == Bus::Spi { format!("SPI mode {mode}") } else { bus.facts().0.to_string() };
                let (name, n) = (format!("{kind} on {}", w.signals[got[0]].name), x.len());
                v.clone().update(cx, |v, cx| {
                    v.lanes.push(Lane::Words { name, words: Arc::new(x) });
                    v.picked = Some(v.lanes.len() - 1);
                    cx.notify();
                });
                if wrong > 0 {
                    self.say(format!("{wrong} of {n} pieces are wrong. They are marked red."), false, cx);
                }
            }
            Err(e) => self.say(format!("{e}."), false, cx),
        }
        cx.notify();
    }

    pub fn chip_command(&mut self, id: &str, cx: &mut Context<Self>) -> bool {
        let Some(k) = &self.chip else { return false };
        let view = k.view.clone();
        let see = |cx: &mut Context<Self>, f: &dyn Fn(&mut WaveView, &mut Context<WaveView>)| if let Some(v) = &view { v.update(cx, |v, cx| f(v, cx)) };
        match id {
            "file.save" => _ = self.save_chip(cx),
            "run" => self.run_chip(false, cx),
            "run.all" => self.run_chip(true, cx),
            "run.stop" => self.stop_chip(cx),
            "view.fit" => see(cx, &|v, cx| v.fit(cx)),
            "view.in" => see(cx, &|v, cx| v.closer(1.6, cx)),
            "view.out" => see(cx, &|v, cx| v.closer(1. / 1.6, cx)),
            "view.next" => see(cx, &|v, cx| v.edge(true, cx)),
            "view.last" => see(cx, &|v, cx| v.edge(false, cx)),
            "edit.delete" => see(cx, &|v, cx| if let Some(i) = v.picked.take().filter(|i| *i < v.lanes.len()) { v.lanes.remove(i); cx.notify() }),
            _ => return false,
        }
        cx.notify();
        true
    }

    // ---------- drawing

    pub fn chip_page(&self, k: &Chip, cx: &Context<Self>) -> Div {
        let t = &self.theme;
        let waves_only = k.design.modules.is_empty();
        let on_synth = k.on_synth && !waves_only;
        let mid = quarter_kit::dock::split(&t).flex_col().flex_1().min_w_0().min_h_0()
            .when(!waves_only, |d| d.child(self.chip_tabs(k, cx)))
            .when(!waves_only && !on_synth, |d| d.child(self.chip_source(k, cx)))
            .when(!on_synth, |d| d.child(self.chip_waves(k, cx)))
            .when(on_synth, |d| d.child(self.chip_synth(k, cx)));
        quarter_kit::dock::split(&t).flex_1().min_h_0().min_w_0()
            .when(!waves_only, |d| d.child(self.chip_tests(k, cx)))
            .child(mid)
            .when(!waves_only && !on_synth, |d| d.child(self.chip_said(k, cx)))
    }

    fn chip_tabs(&self, k: &Chip, cx: &Context<Self>) -> Div {
        let t = &self.theme;
        let tab = |id: &'static str, name: &'static str, on: bool| quarter_kit::pieces::chip(t, id, name, on).on_click(cx.listener(move |s, _, _, cx| {
            if let Some(k) = &mut s.chip { k.on_synth = id == "tab-synth" }
            cx.notify();
        }));
        div().flex().flex_none().items_center().gap_1().h(px(34.)).px_2().child(tab("tab-sim", "Simulation", !k.on_synth)).child(tab("tab-synth", "Synthesis", k.on_synth))
    }

    /// Synthesizes the design with Yosys, which is a separate program on this computer.
    pub fn run_synth(&mut self, cx: &mut Context<Self>) {
        if !self.save_chip(cx) {
            return;
        }
        let Some(k) = &mut self.chip else { return };
        if k.synthing {
            return;
        }
        let root = k.root.clone();
        if !trusted(Answers::mine().as_ref(), &root) {
            return self.ask_to_trust(root, Wanted::Synthesis, cx);
        }
        let Some(k) = &mut self.chip else { return };
        (k.synthing, k.synth_stop) = (true, Arc::default());
        let (tools, stop, root, target) = (k.tools.clone(), k.synth_stop.clone(), k.root.clone(), k.target);
        let (same, out) = (root.clone(), workshop(&root, "synth"));
        let work = cx.background_spawn(async move {
            // The files as they are now.
            let d = Design::folder(&root);
            let top = quarter_chip::choose_top(&d, None)?;
            let files = quarter_chip::source_files(&d, &top);
            Ok::<_, String>((quarter_chip::synth(&files, &d.includes, &top, target, &tools, &out, SYNTH_LIMIT, &stop), d.sum))
        });
        cx.spawn(async move |this, cx| {
            let done = work.await;
            this.update(cx, |s, cx| {
                let Some(k) = s.chip.as_mut().filter(|k| k.root == same) else { return };
                k.synthing = false;
                match done {
                    Ok(r) => k.synth = Some(r),
                    Err(e) => s.say(e, false, cx),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// The page or the workbook of the last synthesis.
    pub fn write_synth(&mut self, kind: As, cx: &mut Context<Self>) {
        let Some(k) = &self.chip else { return };
        let Some((r, sum)) = &k.synth else { return self.say("Synthesize the design first, so that the report has a result.", false, cx) };
        if *sum != k.design.sum || k.dirty() {
            return self.say("The design changed after it was synthesized. Synthesize it again, so that the report is of this text.", false, cx);
        }
        let files = quarter_chip::source_files(&k.design, &r.top);
        let sources: Vec<(String, Vec<u8>)> = files.iter().filter_map(|f| Some((quarter_report::place::within(f, &k.root), std::fs::read(f).ok()?))).collect();
        let version = k.tools.yosys.as_ref().map(|t| t.version.clone()).unwrap_or_default();
        let report = voltage::synth_out::report(r, "", &version, &sources);
        keep(&report, kind, &k.root.clone(), &format!("{}-synthesis", r.top), cx, |s: &mut Self, text, good, cx| s.say(text, good, cx));
    }

    fn chip_synth(&self, k: &Chip, cx: &Context<Self>) -> Div {
        let t = &self.theme;
        let word = |s: String| div().text_size(px(quarter_kit::scale::LABEL)).line_height(relative(1.45)).text_color(c(t.ink_2)).child(s).into_any_element();
        let mut body: Vec<AnyElement> = vec![];
        let targets = Target::ALL.iter().map(|x| {
            let x = *x;
            quarter_kit::pieces::chip(t, SharedString::from(format!("target {}", x.name())), x.label(), k.target == x).on_click(cx.listener(move |s, _, _, cx| {
                if let Some(k) = s.chip.as_mut().filter(|k| !k.synthing) { k.target = x }
                cx.notify();
            }))
        });
        let top = quarter_chip::choose_top(&k.design, None);
        body.push(div().flex().flex_wrap().items_center().gap_1().child(div().pr_1().text_size(px(quarter_kit::scale::LABEL)).text_color(c(t.ink_3)).child("For")).children(targets).into_any_element());
        body.push(div().flex().items_center().gap_2().child(if k.synthing {
            button(t, "synth-stop", "Stop", Some("square"), Kind::Quiet, cx.listener(|s, _, _, cx| {
                if let Some(k) = &s.chip { k.synth_stop.store(true, Ordering::Relaxed) }
                cx.notify();
            }))
        } else {
            button(t, "synth-run", "Synthesize", Some("play"), Kind::Primary, cx.listener(|s, _, _, cx| s.run_synth(cx)))
        }).child(div().text_size(px(quarter_kit::scale::LABEL)).text_color(c(t.ink_3)).child(match &top { Ok(n) => format!("top module: {n}"), Err(e) => e.clone() })).into_any_element());
        body.push(word("Synthesis only. Yosys turns the design into gates, or into the parts of one kind of FPGA, and counts them. Nothing is placed, nothing is routed, nothing is timed, and nothing is fitted into a device.".into()));
        let missing = k.tools.yosys.is_none() || k.synth.as_ref().is_some_and(|r| r.0.result == SynthResult::Missing);
        if missing {
            let line = Tools::get_yosys();
            body.push(word("Yosys is not installed on this computer, so nothing can be synthesized. Voltage never installs or downloads it.".into()));
            body.push(div().flex().items_center().gap_1().p_2().rounded_md().bg(c(t.surface_sunken)).font_family(t.font_mono).text_size(px(quarter_kit::scale::LABEL)).child(div().flex_1().min_w_0().child(line)).child(icon_button(t, "copy-yosys", "copy", "Copy", false, cx.listener(move |_, _, _, cx| cx.write_to_clipboard(gpui::ClipboardItem::new_string(line.into()))))).into_any_element());
            body.push(button(t, "look-yosys", "I have it now", Some("refresh-cw"), Kind::Quiet, cx.listener(|_, _, _, cx| {
                let work = cx.background_spawn(async { Tools::find() });
                cx.spawn(async move |this, cx| {
                    let tools = work.await;
                    this.update(cx, |s, cx| {
                        let none = tools.yosys.is_none();
                        if let Some(k) = &mut s.chip { k.tools = Arc::new(tools); k.synth = None }
                        if none { s.say("Voltage does not find Yosys yet. When it was just installed, starting Voltage again may help.", false, cx) }
                        cx.notify();
                    })
                    .ok();
                })
                .detach();
            })).into_any_element());
        }
        if let Some((r, sum)) = k.synth.as_ref().filter(|r| r.0.result != SynthResult::Missing) {
            // Typed and not saved is a change too.
            let held = *sum == k.design.sum && !k.dirty();
            let ink = match r.result { SynthResult::Synthesized if held => t.added_edge, SynthResult::Errors => t.removed_edge, _ => t.ink_3 };
            let glyph = match r.result { SynthResult::Synthesized => "circle-check", SynthResult::Errors => "circle-x", _ => "info" };
            body.push(div().flex().items_start().gap_2().child(div().pt_0p5().child(icon(glyph, 16., c(ink)))).child(div().flex_1().min_w_0().text_size(px(quarter_kit::scale::BODY)).font_weight(FontWeight::MEDIUM).child(r.line())).into_any_element());
            if !held {
                body.push(word("This is from before the last change. Synthesize again.".into()));
            }
            if let Some(cn) = &r.counts {
                let row = |a: String, b: String, strong: bool| div().flex().items_center().h(px(24.)).px_2().when(strong, |d| d.font_weight(FontWeight::SEMIBOLD)).child(div().flex_1().min_w_0().truncate().font_family(t.font_mono).text_size(px(quarter_kit::scale::LABEL)).child(a)).child(div().flex_none().text_size(px(quarter_kit::scale::LABEL)).child(b)).into_any_element();
                let mut rows = vec![row("cells".into(), cn.cells.to_string(), true)];
                rows.extend(cn.luts.map(|l| row("LUTs".into(), l.to_string(), true)));
                rows.push(row("flip-flops".into(), cn.flip_flops.to_string(), true));
                rows.extend(cn.by_type.iter().map(|(n, c)| row(n.clone(), c.to_string(), false)));
                body.push(div().flex().flex_col().rounded_lg().bg(c(t.surface_sunken)).py_1().children(rows).into_any_element());
            }
            for (i, n) in r.notes.iter().take(60).enumerate() {
                let (file, line) = (if n.file.is_absolute() { n.file.clone() } else { k.root.join(&n.file) }, n.line);
                let at = if line > 0 { format!("{}, line {line}", n.file.file_name().unwrap_or_default().to_string_lossy()) } else { "no line named".into() };
                body.push(quarter_kit::reach(t, div().id(("synth-note", i))).role(Role::ListItem).aria_label(SharedString::from(n.text.clone())).flex().flex_none().items_start().gap_2().p_2().rounded_lg().cursor_pointer().hover(|h| h.bg(c(t.surface_hover)))
                    .child(div().pt_0p5().child(icon(if n.wrong { "circle-x" } else { "alert" }, 14., c(if n.wrong { t.removed_edge } else { t.changed_edge }))))
                    .child(div().flex_1().min_w_0().child(div().text_size(px(quarter_kit::scale::LABEL)).child(n.text.clone())).child(div().text_size(px(quarter_kit::scale::NOTE)).text_color(c(t.ink_3)).child(at)).children(n.help.clone().map(|h| div().pt_1().text_size(px(quarter_kit::scale::LABEL)).line_height(relative(1.4)).text_color(c(t.ink_2)).child(h))))
                    .on_click(cx.listener(move |s, _, _, cx| if line > 0 { s.chip_file(&file, line, cx) })).into_any_element());
            }
            if r.counts.is_some() && held {
                body.push(div().flex().gap_2().child(button(t, "synth-report", "Save report…", Some("file-text"), Kind::Quiet, cx.listener(|s, _, _, cx| s.write_synth(As::Page, cx)))).child(button(t, "synth-excel", "Export to Excel…", None, Kind::Quiet, cx.listener(|s, _, _, cx| s.write_synth(As::Excel, cx)))).into_any_element());
            }
        }
        quarter_kit::dock::region(t).flex().flex_col().flex_1().min_h_0().min_w_0().child(div().id("chip-synth").flex().flex_col().gap_2().flex_1().min_h_0().overflow_y_scroll().follows_focus().p_3().children(body))
    }

    fn chip_tests(&self, k: &Chip, cx: &Context<Self>) -> Div {
        let t = &self.theme;
        let row = |id: SharedString, on: bool| quarter_kit::reach(t, div().id(id.clone())).role(Role::ListItem).aria_label(id).aria_selected(on).flex().flex_none().items_center().gap_2().h(px(28.)).px_1p5().mx_1().rounded_md().cursor_pointer().when(on, |d| d.bg(c(t.surface_selected))).when(!on, |d| d.hover(|h| h.bg(c(t.surface_hover))));
        let held = k.design.tests.iter().filter_map(|x| k.result(&x.name)).filter(|r| r.1);
        let (ran, done) = held.fold((0, 0), |n, r| (n.0 + 1, n.1 + usize::from(r.0.verdict == Verdict::Passed)));
        let tests = k.design.tests.iter().map(|x| {
            let (now, name) = (k.result(&x.name), x.name.clone());
            let (v, held) = (now.map(|r| r.0), now.is_some_and(|r| r.1));
            let running = k.running.as_ref() == Some(&x.name);
            let (glyph, _) = face(v.map(|v| v.verdict));
            // From before the last change: grey, since nobody knows what it would come to now.
            let ink = match v.map(|v| v.verdict).filter(|_| held) { Some(Verdict::Passed) => t.added_edge, Some(v) if went_wrong(v) => t.removed_edge, Some(Verdict::Silent) => t.changed_edge, _ => t.ink_3 };
            row(format!("test {}", x.name).into(), k.test.as_ref() == Some(&x.name))
                .child(if running { quarter_kit::busy_mark("voltage", 14., c(t.action), cx) } else { icon(glyph, 14., c(ink)) })
                .child(div().flex_1().min_w_0().truncate().font_weight(FontWeight::MEDIUM).child(x.name.clone()))
                .children(v.map(|v| div().flex_none().text_size(px(quarter_kit::scale::NOTE)).text_color(c(t.ink_3)).child(format!("{:.1} s", v.seconds))))
                .on_click(cx.listener(move |s, _, _, cx| s.pick_test(&name, cx)))
        });
        let others = k.design.modules.iter().filter(|m| !k.design.tests.iter().any(|x| x.name == m.name)).map(|m| {
            let (file, line) = (m.file.clone(), m.line);
            let on = k.file.as_ref().is_some_and(|f| f.disk.path == m.file);
            row(format!("module {}", m.name).into(), on)
                .child(icon(if m.package { "package" } else { "cpu" }, 14., c(t.ink_3)))
                .child(div().flex_1().min_w_0().truncate().child(m.name.clone()))
                .child(div().flex_none().text_size(px(quarter_kit::scale::NOTE)).text_color(c(t.ink_3)).child(if m.package { "package".into() } else { format!("{} ports", m.ports.len()) }))
                .on_click(cx.listener(move |s, _, _, cx| s.chip_file(&file, line, cx)))
        });
        quarter_kit::dock::region(t).flex().flex_col().flex_none().w(px(236.)).min_h_0()
            .child(div().flex().items_center().gap_2().px_3().pt_2().pb_1().child(div().flex_1().child(small_title(t, "Tests"))).when(!k.results.is_empty(), |d| d.child(div().text_size(px(quarter_kit::scale::LABEL)).text_color(c(t.ink_3)).child(if ran == 0 { "run them again".into() } else { format!("{done} of {} passed", k.design.tests.len()) }))))
            .child(div().px_2().pb_2().child(if k.running.is_some() { button(t, "run.stop", "Stop", Some("square"), Kind::Quiet, cx.listener(|s, _, _, cx| s.stop_chip(cx))) } else { button(t, "run.all", "Run all", Some("play"), Kind::Primary, cx.listener(|s, _, _, cx| s.run_chip(true, cx))) }))
            .child(div().id("chip-tests").flex().flex_col().flex_1().min_h_0().overflow_y_scroll().follows_focus().pb_2()
                .when(k.design.tests.is_empty(), |d| d.child(div().px_3().text_size(px(quarter_kit::scale::LABEL)).text_color(c(t.ink_3)).line_height(relative(1.45)).child("No test yet. A test is a module without ports that begins by itself, with an \"initial\" block.")))
                .children(tests)
                .child(div().px_3().pt_3().pb_1().child(small_title(t, "Design")))
                .children(others))
    }

    fn chip_source(&self, k: &Chip, cx: &Context<Self>) -> Div {
        let t = &self.theme;
        let Some(f) = &k.file else { return quarter_kit::dock::region(t).flex_1() };
        let lines = f.area.read(cx).text().matches('\n').count() + 1;
        let notes: HashMap<usize, bool> = match &k.live {
            Some(v) => v.iter().map(|n| (n.line, n.wrong)).collect(),
            None => k.test.as_ref().and_then(|x| k.results.get(x)).into_iter().flat_map(|r| &r.0.notes).filter(|n| same_file(&n.file, &f.disk.path, &k.root)).map(|n| (n.line, n.wrong)).collect(),
        };
        let name = quarter_report::place::within(&f.disk.path, &k.root);
        // Only the numbers in sight are drawn.
        let first = (f32::from(-k.scroll.offset().y) / 20.).max(0.) as usize;
        let numbers = div().relative().flex_none().w(px(46.)).h(px(lines as f32 * 20.)).children((first + 1..=(first + 120).min(lines)).map(|n| {
            let mark = notes.get(&n);
            div().absolute().top(px((n - 1) as f32 * 20.)).right(px(12.)).h(px(20.)).flex().items_center().gap_1().text_size(px(quarter_kit::scale::NOTE)).font_family(t.font_mono).text_color(c(match mark { Some(true) => t.removed_ink, Some(false) => t.changed_ink, None => t.ink_3 })).when(mark.is_some(), |d| d.font_weight(FontWeight::SEMIBOLD)).child(n.to_string())
        }));
        quarter_kit::dock::region(t).flex().flex_col().flex_1().min_h_0().min_w_0().overflow_hidden()
            .child(div().flex().flex_none().items_center().gap_2().h(px(34.)).px_3().child(icon("file-code", 14., c(t.ink_3))).child(div().truncate().font_weight(FontWeight::MEDIUM).child(name)).when(f.dirty, |d| d.child(div().size(px(7.)).rounded_full().bg(c(t.action)))).child(div().flex_1())
                .child(icon_button(t, "chip-save", "save", "Save", false, cx.listener(|s, _, _, cx| _ = s.save_chip(cx))))
                .child(button(t, "run", "Run this test", Some("play"), Kind::Quiet, cx.listener(|s, _, _, cx| s.run_chip(false, cx)))))
            .child(div().id("chip-source").flex_1().min_h_0().overflow_y_scroll().track_scroll(&k.scroll).child(div().flex().child(numbers).child(div().flex_1().min_w_0().pr_2().child(f.area.clone()))))
    }

    /// The signals at the left of the waves, as a tree of modules, or those that a search finds.
    fn chip_signals(&self, k: &Chip, v: &Entity<WaveView>, cx: &Context<Self>) -> Div {
        let t = &self.theme;
        let view = v.read(cx);
        let w = &view.waves;
        let text = k.find.read(cx).text().trim().to_lowercase();
        let signal = |i: usize, deep: usize, whole: bool| {
            let s = &w.signals[i];
            let on = view.has(i);
            let name = if whole { w.path(i) } else { s.name.clone() };
            quarter_kit::reach(t, div().id(("sig", i))).role(Role::CheckBox).aria_label(SharedString::from(name.clone())).aria_selected(on).flex().flex_none().items_center().gap_1p5().h(px(23.)).pl(px(8. + 12. * deep as f32)).pr_2().rounded_md().cursor_pointer().hover(|h| h.bg(c(t.surface_hover)))
                .child(div().flex().flex_none().items_center().justify_center().size(px(14.)).rounded_full().bg(c(t.surface_selected)).when(on, |d| d.bg(c(t.action)).child(icon("check", 10., c(t.ink_on_brand)))))
                .child(div().flex_1().min_w_0().truncate().text_size(px(quarter_kit::scale::LABEL)).child(name)).child(div().flex_none().text_size(px(quarter_kit::scale::NOTE)).font_family(t.font_mono).text_color(c(t.ink_3)).child(s.range.clone()))
                .on_click(cx.listener(move |s, _, _, cx| {
                    if s.chip.as_ref().is_some_and(|k| k.bus.is_some()) {
                        return s.bus_signal(i, cx);
                    }
                    if let Some(v) = s.chip.as_ref().and_then(|k| k.view.clone()) {
                        v.update(cx, |v, cx| v.toggle(i, cx));
                    }
                }))
                .into_any_element()
        };
        let mut rows: Vec<AnyElement> = vec![];
        if text.is_empty() {
            let mut todo: Vec<(usize, usize)> = (0..w.scopes.len()).rev().filter(|i| w.scopes[*i].parent.is_none() && w.scopes[*i].name != "quarter_waves").map(|i| (i, 0)).collect();
            while let Some((i, deep)) = todo.pop() {
                let open = k.unfolded.contains(&i);
                rows.push(quarter_kit::reach(t, div().id(("scope", i))).role(Role::TreeItem).aria_label(SharedString::from(w.scopes[i].name.clone())).flex().flex_none().items_center().gap_1p5().h(px(24.)).pl(px(4. + 12. * deep as f32)).pr_2().rounded_md().cursor_pointer().hover(|h| h.bg(c(t.surface_hover))).child(icon(if open { "chevron-down" } else { "chevron-right" }, 12., c(t.ink_3))).child(div().truncate().font_weight(FontWeight::MEDIUM).text_size(px(quarter_kit::scale::LABEL)).child(w.scopes[i].name.clone())).on_click(cx.listener(move |s, _, _, cx| {
                    if let Some(k) = &mut s.chip {
                        if k.unfolded.contains(&i) { k.unfolded.retain(|x| *x != i) } else { k.unfolded.push(i) }
                    }
                    cx.notify();
                })).into_any_element());
                if open {
                    rows.extend((0..w.signals.len()).filter(|s| w.signals[*s].scope == i).take(400).map(|s| signal(s, deep + 1, false)));
                    todo.extend((0..w.scopes.len()).rev().filter(|s| w.scopes[*s].parent == Some(i)).map(|s| (s, deep + 1)));
                }
            }
        } else {
            rows.extend((0..w.signals.len()).filter(|i| w.path(*i).to_lowercase().contains(&text)).take(200).map(|i| signal(i, 0, true)));
        }
        div().flex().flex_col().flex_none().w(px(216.)).min_h_0()
            .child(div().flex().flex_none().items_center().gap_1p5().m_1p5().h(px(27.)).px_2().rounded_md().bg(c(t.surface_hover)).child(icon("search", 13., c(t.ink_3))).child(div().flex_1().min_w_0().child(k.find.clone())))
            .child(div().id("chip-signals").flex().flex_col().flex_1().min_h_0().overflow_y_scroll().follows_focus().px_1().pb_2().children(rows))
    }

    fn chip_waves(&self, k: &Chip, cx: &Context<Self>) -> Div {
        let t = &self.theme;
        let frame = quarter_kit::dock::region(t).flex().flex_col().flex_1().min_h_0().min_w_0().overflow_hidden();
        let Some(v) = &k.view else {
            return frame.items_center().justify_center().child(div().text_size(px(quarter_kit::scale::LABEL)).text_color(c(t.ink_3)).child(if k.running.is_some() { "The waves come when the test is through." } else { "Run a test, and its waves are here." }));
        };
        let view = v.read(cx);
        let chip = |id: &'static str, name: &'static str, on: bool| -> Stateful<Div> { quarter_kit::reach(t, div().id(id)).role(Role::Button).aria_label(name).aria_selected(on).flex().flex_none().items_center().h(px(22.)).px_2().rounded_md().cursor_pointer().text_size(px(quarter_kit::scale::LABEL)).when(on, |d| d.bg(c(t.action_soft)).text_color(c(t.action_soft_ink))).when(!on, |d| d.text_color(c(t.ink_2)).hover(|h| h.bg(c(t.surface_hover)))).child(name) };
        let mut head = div().flex().flex_none().items_center().gap_1().h(px(34.)).px_2();
        if let Some((bus, got)) = &k.bus {
            let (name, want) = bus.facts();
            if *bus == Bus::Spi {
                for (id, name, m) in [("spi-by", "Find the mode", None), ("spi-0", "0", Some(0)), ("spi-1", "1", Some(1)), ("spi-2", "2", Some(2)), ("spi-3", "3", Some(3))] {
                    head = head.child(chip(id, name, k.spi == m).on_click(cx.listener(move |s, _, _, cx| {
                        if let Some(k) = &mut s.chip { k.spi = m }
                        cx.notify();
                    })));
                }
            }
            head = head.child(div().text_color(c(t.action_soft_ink)).font_weight(FontWeight::MEDIUM).child(format!("{name}: press {} at the left", want.get(got.len()).unwrap_or(&"a signal")))).child(chip("bus-off", "Leave it", false).on_click(cx.listener(|s, _, _, cx| {
                if let Some(k) = &mut s.chip { k.bus = None }
                cx.notify();
            })));
        } else if let Some(Lane::Signal { signal, radix, analog }) = view.picked.and_then(|i| view.lanes.get(i)) {
            let track = view.waves.track(*signal);
            head = head.child(div().px_1().font_weight(FontWeight::MEDIUM).child(view.waves.signals[*signal].name.clone()));
            if track.wide > 1 && !track.is_real() {
                for (id, name, r) in [("r-hex", "Hex", Radix::Hex), ("r-dec", "Number", Radix::Decimal), ("r-sig", "With sign", Radix::Signed), ("r-bin", "Bits", Radix::Binary), ("r-txt", "Letters", Radix::Text)] {
                    head = head.child(chip(id, name, *radix == r).on_click(cx.listener(move |s, _, _, cx| s.change_lane(cx, |x, _| *x = r))));
                }
                head = head.child(chip("r-curve", "Curve", *analog).on_click(cx.listener(|s, _, _, cx| s.change_lane(cx, |_, a| *a = !*a))));
            }
            if let Some(f) = track.beat(view.waves.step) {
                head = head.child(div().px_1().text_size(px(quarter_kit::scale::LABEL)).text_color(c(t.ink_3)).child(quarter_kit::chart::si(f, "Hz")));
            }
        } else {
            head = head.child(div().text_size(px(quarter_kit::scale::LABEL)).text_color(c(t.ink_3)).child("Press a signal for its value, with Shift for a second cursor"));
        }
        if let [Some(a), Some(b)] = view.cursors {
            let d = b.abs_diff(a) as f64 * view.waves.step;
            head = head.child(div().px_2().font_family(t.font_mono).text_size(px(quarter_kit::scale::LABEL)).child(format!("{} apart{}", time(d), if d > 0. { format!(", {}", quarter_kit::chart::si(1. / d, "Hz")) } else { String::new() })));
        }
        head = head.child(div().flex_1());
        if k.bus.is_none() {
            head = head.child(div().text_size(px(quarter_kit::scale::LABEL)).text_color(c(t.ink_3)).child("Read"));
            for (n, (b, name, _)) in Bus::ALL.into_iter().enumerate() {
                head = head.child(quarter_kit::reach(t, div().id(("bus", n))).role(Role::Button).aria_label(name).flex().items_center().h(px(22.)).px_1p5().rounded_md().cursor_pointer().text_size(px(quarter_kit::scale::LABEL)).text_color(c(t.ink_2)).hover(|h| h.bg(c(t.surface_hover))).child(name).on_click(cx.listener(move |s, _, _, cx| {
                    if let Some(k) = &mut s.chip { k.bus = Some((b, vec![])) }
                    cx.notify();
                })));
            }
        }
        frame.child(head).child(div().flex().flex_1().min_h_0().child(self.chip_signals(k, v, cx)).child(div().flex_1().min_w_0().min_h_0().child(v.clone())))
            .children(view.waves.doubt.clone().map(|d| div().flex_none().px_3().py_1().text_size(px(quarter_kit::scale::LABEL)).text_color(c(t.changed_ink)).child(format!("The file of waves is not whole: {d}."))))
    }

    fn chip_said(&self, k: &Chip, cx: &Context<Self>) -> Div {
        let t = &self.theme;
        let frame = quarter_kit::dock::region(t).flex().flex_col().flex_none().w(px(310.)).min_h_0();
        // Without a test there are still the mistakes of the file that is open.
        let name = k.test.as_deref().unwrap_or("");
        let l = k.design.tests.iter().find(|x| x.name == name).map(|x| x.language).or(k.file.as_ref().and_then(|f| language(&f.disk.path))).unwrap_or(Language::Verilog);
        let mut body: Vec<AnyElement> = vec![];
        let now = k.result(name);
        let (r, held) = (now.map(|r| r.0), now.is_some_and(|r| r.1));
        let (glyph, say) = face(r.map(|r| r.verdict));
        let say = if now.is_some() && !held { format!("{say}, before the last change") } else { say.to_string() };
        let ink = match r.map(|r| r.verdict).filter(|_| held) { Some(Verdict::Passed) => t.added_edge, Some(v) if went_wrong(v) => t.removed_edge, Some(Verdict::Silent) => t.changed_edge, _ => t.ink_3 };
        if k.test.is_some() {
            body.push(div().flex().items_center().gap_2().child(icon(glyph, 18., c(ink))).child(div().flex_1().min_w_0().child(div().truncate().text_size(px(quarter_kit::scale::BODY)).font_weight(FontWeight::SEMIBOLD).child(name.to_string())).child(div().text_size(px(quarter_kit::scale::LABEL)).text_color(c(t.ink_2)).child(say))).into_any_element());
        }
        let word = |s: String| div().text_size(px(quarter_kit::scale::LABEL)).line_height(relative(1.45)).text_color(c(t.ink_2)).child(s).into_any_element();
        match r.map(|r| r.verdict) {
            Some(Verdict::Silent) => body.push(word("It ran to its end, but nothing in it says whether that was right. Let the test compare the result, and write $error when it is wrong or $display(\"PASS\") when it is right.".into())),
            Some(Verdict::Endless) => body.push(word(format!("It was ended after {:.0} s. Often a $finish is missing, or the test waits for something that never comes: look at the end of the waves.", r.map_or(0., |r| r.seconds)))),
            Some(Verdict::Full) => body.push(word(format!("It was ended after {:.0} s, because its file of waves grew over 2 GB. Let $dumpvars name only the signals that you need, or let the test run for a shorter time.", r.map_or(0., |r| r.seconds)))),
            _ => {}
        }
        if r.is_some_and(|r| r.verdict == Verdict::Missing) || (l == Language::Verilog && k.tools.iverilog.is_none()) || (l == Language::Vhdl && k.tools.ghdl.is_none()) {
            let line = Tools::get(l);
            body.push(word(format!("To run it, Voltage needs {}. It is free, and this line gets it:", if l == Language::Verilog { "Icarus Verilog" } else { "GHDL" })));
            body.push(div().flex().items_center().gap_1().p_2().rounded_md().bg(c(t.surface_sunken)).font_family(t.font_mono).text_size(px(quarter_kit::scale::LABEL)).child(div().flex_1().min_w_0().child(line)).child(icon_button(t, "copy-get", "copy", "Copy", false, cx.listener(move |_, _, _, cx| cx.write_to_clipboard(gpui::ClipboardItem::new_string(line.into()))))).into_any_element());
            body.push(button(t, "look-again", "I have it now", Some("refresh-cw"), Kind::Quiet, cx.listener(|_, _, _, cx| {
                // It starts each program once to ask for its version, so not on the window's own time.
                let work = cx.background_spawn(async { Tools::find() });
                cx.spawn(async move |this, cx| {
                    let tools = work.await;
                    this.update(cx, |s, cx| {
                        let none = tools.iverilog.is_none() && tools.ghdl.is_none();
                        if let Some(k) = &mut s.chip { k.tools = Arc::new(tools) }
                        if none { s.say("Voltage does not find it yet. When it was just installed, starting Voltage again may help.", false, cx) }
                        cx.notify();
                    })
                    .ok();
                })
                .detach();
            })).into_any_element());
        }
        // What is wrong with the text as it stands comes first. What the last run said of the same line is older.
        let live: Vec<&Note> = k.live.iter().flatten().collect();
        // Of the file that is open, what was looked at just now is all there is to say. Of the others, the last run knows.
        let told: Vec<&Note> = r.into_iter().flat_map(|r| &r.notes).filter(|n| k.live.is_none() || k.file.as_ref().is_none_or(|f| !same_file(&n.file, &f.disk.path, &k.root))).collect();
        let file_of = k.file.as_ref().map(|f| f.disk.path.file_name().unwrap_or_default().to_string_lossy().into_owned()).unwrap_or_default();
        if !live.is_empty() {
            body.push(div().pt_1().child(small_title(t, format!("In {file_of}, as it is now"))).into_any_element());
        }
        let (first, none) = (live.len(), k.test.is_none() && live.is_empty());
        if k.unasked && k.file.is_some() {
            body.push(word(NOT_LOOKED.into()));
        } else if none && k.file.is_some() {
            body.push(word(if k.live.is_some() { format!("The simulator found no errors in {file_of}.") } else { "Mistakes in the file stand here while you type.".into() }));
        }
        for (i, n) in live.iter().copied().chain(told).take(60).enumerate() {
            if i == first {
                body.push(div().pt_1().child(small_title(t, if held { "From the run" } else { "From the last run, before the change" })).into_any_element());
            }
            let (file, line) = (if n.file.is_absolute() { n.file.clone() } else { k.root.join(&n.file) }, n.line);
            let at = if line > 0 { format!("{}, line {line}", n.file.file_name().unwrap_or_default().to_string_lossy()) } else { "no line named".into() };
            body.push(quarter_kit::reach(t, div().id(("note", i))).role(Role::ListItem).aria_label(SharedString::from(n.text.clone())).flex().flex_none().items_start().gap_2().p_2().rounded_lg().cursor_pointer().hover(|h| h.bg(c(t.surface_hover)))
                .child(div().pt_0p5().child(icon(if n.wrong { "circle-x" } else { "alert" }, 14., c(if n.wrong { t.removed_edge } else { t.changed_edge }))))
                .child(div().flex_1().min_w_0().child(div().text_size(px(quarter_kit::scale::LABEL)).child(n.text.clone())).child(div().text_size(px(quarter_kit::scale::NOTE)).text_color(c(t.ink_3)).child(at)).children(n.help.clone().map(|h| div().pt_1().text_size(px(quarter_kit::scale::LABEL)).line_height(relative(1.4)).text_color(c(t.ink_2)).child(h))))
                .on_click(cx.listener(move |s, _, _, cx| if line > 0 { s.chip_file(&file, line, cx) })).into_any_element());
        }
        let differs = k.differs.get(name).map_or(&[][..], Vec::as_slice);
        if !differs.is_empty() {
            body.push(div().pt_2().child(small_title(t, "Other than in the run before")).into_any_element());
            for (i, (path, at)) in differs.iter().take(12).enumerate() {
                let (p, s) = (path.clone(), *at);
                body.push(quarter_kit::reach(t, div().id(("differ", i))).role(Role::ListItem).aria_label(SharedString::from(path.clone())).flex().flex_none().items_center().gap_2().h(px(24.)).px_1p5().rounded_md().cursor_pointer().hover(|h| h.bg(c(t.surface_hover))).child(div().flex_1().min_w_0().truncate().text_size(px(quarter_kit::scale::LABEL)).child(path.clone())).child(div().flex_none().font_family(t.font_mono).text_size(px(quarter_kit::scale::NOTE)).text_color(c(t.ink_3)).child(time(*at))).on_click(cx.listener(move |x, _, _, cx| {
                    if let Some(v) = x.chip.as_ref().and_then(|k| k.view.clone()) {
                        v.update(cx, |v, cx| {
                            if let Some(i) = (0..v.waves.signals.len()).find(|i| v.waves.path(*i) == p) {
                                if !v.has(i) {
                                    v.toggle(i, cx);
                                }
                                v.picked = v.lanes.iter().position(|l| matches!(l, Lane::Signal { signal, .. } if *signal == i));
                            }
                            let t = (s / v.waves.step).round() as u64;
                            v.visit(t, cx);
                        });
                    }
                })).into_any_element());
            }
            if differs.len() > 12 {
                body.push(word(format!("and {} more. The first is the one to look at: the others often follow from it.", differs.len() - 12)));
            }
        }
        if let Some(r) = r.filter(|r| !r.said.trim().is_empty()) {
            body.push(div().pt_2().child(small_title(t, "What it wrote")).into_any_element());
            // The beginning and the end: the sum of a long run stands last.
            let lines: Vec<&str> = r.said.lines().collect();
            let line = |l: String, ink| div().flex_none().font_family(t.font_mono).text_size(px(quarter_kit::scale::NOTE)).line_height(px(17.)).text_color(c(ink)).child(l).into_any_element();
            let (head, tail) = if lines.len() > 400 { (&lines[..200], &lines[lines.len() - 200..]) } else { (&lines[..], &[][..]) };
            body.extend(head.iter().map(|l| line(l.to_string(), t.ink_2)));
            if !tail.is_empty() {
                body.push(line(format!("({} lines are not shown here)", lines.len() - 400), t.ink_3));
                body.extend(tail.iter().map(|l| line(l.to_string(), t.ink_2)));
            }
        }
        frame.child(div().id("chip-said").flex().flex_col().flex_1().min_h_0().overflow_y_scroll().follows_focus().p_3().gap_2().children(body))
    }
}

/// A tool names a file as it was given, or from where it ran.
fn same_file(n: &Path, f: &Path, root: &Path) -> bool {
    n == f || root.join(n) == f || (!n.is_absolute() && f.ends_with(n))
}

fn read_waves(f: &Path) -> Result<Waves, String> {
    std::fs::File::open(f).map_err(|e| e.to_string()).and_then(|f| Waves::vcd(std::io::BufReader::with_capacity(1 << 20, f)))
}

#[cfg(test)]
mod trust_tests {
    use super::*;

    fn folder(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("voltage-ui-trust-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("tb.v"), "module tb;\n  initial $finish;\nendmodule\n").unwrap();
        d
    }

    #[test]
    fn only_a_folder_that_was_said_yes_to_may_run() {
        // The list lies beside the folder, as the real one does: a yes to a plain folder is for what stands in it.
        let base = folder("list");
        let d = base.join("p");
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("tb.v"), "module tb;\nendmodule\n").unwrap();
        let list = Answers::at(&base.join("answers.json"));
        assert!(!trusted(Some(&list), &d), "not asked");
        list.say(&d, false).unwrap();
        assert!(!trusted(Some(&list), &d), "said no");
        list.say(&d, true).unwrap();
        assert!(trusted(Some(&list), &d));
        assert!(!trusted(None, &d), "no list");
        std::fs::write(d.join("later.v"), "module later;\nendmodule\n").unwrap();
        assert!(!trusted(Some(&list), &d), "a file that came later runs on the old yes");
        let _ = std::fs::remove_dir_all(&base);
    }

    /// Run trust compared only the path: another project, put in the place of a trusted one, ran at once.
    #[test]
    fn a_folder_that_was_replaced_by_another_project_may_not_run() {
        let d = folder("replaced");
        let (p, list) = (d.join("p"), Answers::at(&d.join("answers.json")));
        let make = |words: &str| {
            std::fs::create_dir_all(&p).unwrap();
            std::fs::write(p.join("tb.v"), format!("// {words}\nmodule tb;\nendmodule\n")).unwrap();
            for args in [&["init", "-q"][..], &["add", "-A"], &["commit", "-q", "-m", words]] {
                let git = std::process::Command::new("git").args(["-c", "user.name=T", "-c", "user.email=t@e.com", "-c", "commit.gpgsign=false"]).args(args).current_dir(&p).status().unwrap();
                assert!(git.success(), "{args:?}");
            }
        };
        make("mine");
        list.say(&p, true).unwrap();
        assert!(trusted(Some(&list), &p));
        std::fs::rename(&p, d.join("away")).unwrap();
        make("theirs");
        assert!(!trusted(Some(&list), &p), "another project runs on the old yes");
        let _ = std::fs::remove_dir_all(&d);
    }

    /// QA of 23 December: F5 ran the testbench of a downloaded folder with no question. Driven: the window's own `run_chip`,
    /// on a new folder that no list of this person holds. Nothing is queued, nothing runs, and the question is open.
    #[gpui::test]
    fn a_folder_that_is_new_is_asked_about_before_its_testbench_runs(cx: &mut gpui::TestAppContext) {
        let d = folder("window");
        cx.update(|cx| quarter_kit::settings::init("Voltage", &[], cx));
        let (v, cx) = cx.add_window_view(|window, cx| Volt::new(None, window, cx));
        v.update(cx, |v, cx| v.open_design(&d, cx));
        cx.run_until_parked();
        v.update(cx, |v, cx| v.run_chip(true, cx));
        cx.run_until_parked();
        v.read_with(cx, |v, _| {
            let k = v.chip.as_ref().expect("the design is open");
            assert!(k.running.is_none() && k.queue.is_empty() && k.results.is_empty(), "it ran");
        });
        assert!(v.update_in(cx, |_, w, _| quarter_kit::ask::is_open(w)), "no question");
        // Enter was a yes, so the code of the folder ran with a key that is pressed without reading.
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert!(!v.update_in(cx, |_, w, _| quarter_kit::ask::is_open(w)), "Enter answers the question");
        v.read_with(cx, |v, _| {
            let k = v.chip.as_ref().expect("the design is open");
            assert!(k.running.is_none() && k.queue.is_empty() && k.results.is_empty(), "Enter is a yes");
        });
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Security review L1: a design was compiled as soon as it was shown, before anybody was asked. Driven with a simulator
    /// of the test's own, which leaves a mark when it is started.
    #[cfg(unix)]
    #[gpui::test]
    fn a_folder_that_is_new_is_not_compiled_when_it_is_shown(cx: &mut gpui::TestAppContext) {
        use std::os::unix::fs::PermissionsExt;
        let d = folder("look");
        let (mark, sim) = (d.join("compiled"), d.join("sim.sh"));
        std::fs::write(&sim, format!("#!/bin/sh\ntouch '{}'\n", mark.display())).unwrap();
        std::fs::set_permissions(&sim, std::fs::Permissions::from_mode(0o755)).unwrap();
        cx.update(|cx| quarter_kit::settings::init("Voltage", &[], cx));
        let (v, cx) = cx.add_window_view(|window, cx| Volt::new(None, window, cx));
        v.update(cx, |v, cx| v.open_design(&d, cx));
        cx.run_until_parked();
        v.update(cx, |v, cx| {
            let k = v.chip.as_mut().expect("the design is open");
            k.tools = Arc::new(Tools { iverilog: Some(quarter_chip::Tool { path: sim.clone(), version: String::new() }), ghdl: None, yosys: None });
            v.look_while_typing(50, cx);
        });
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
        assert!(!mark.exists(), "compiled with no yes");
        assert!(v.read_with(cx, |v, _| v.chip.as_ref().is_some_and(|k| k.unasked && k.live.is_none())), "the window does not say so");
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Synthesize gave the files of a downloaded folder to Yosys with no question.
    #[gpui::test]
    fn a_folder_that_is_new_is_asked_about_before_it_is_synthesized(cx: &mut gpui::TestAppContext) {
        let d = folder("synth");
        cx.update(|cx| quarter_kit::settings::init("Voltage", &[], cx));
        let (v, cx) = cx.add_window_view(|window, cx| Volt::new(None, window, cx));
        v.update(cx, |v, cx| v.open_design(&d, cx));
        cx.run_until_parked();
        v.update(cx, |v, cx| v.run_synth(cx));
        let idle = |v: &Volt| v.chip.as_ref().is_some_and(|k| !k.synthing && k.synth.is_none());
        assert!(v.read_with(cx, |v, _| idle(v)), "it ran");
        cx.run_until_parked();
        assert!(v.update_in(cx, |_, w, _| quarter_kit::ask::is_open(w)), "no question");
        cx.update(|w, cx| quarter_kit::ask::answer(0, w, cx));
        cx.run_until_parked();
        assert!(v.read_with(cx, |v, _| idle(v)), "Cancel runs nothing");
        let _ = std::fs::remove_dir_all(&d);
    }
}

#[cfg(test)]
mod stale_tests {
    use super::*;

    /// A synthesis stayed green, and could be saved as a report, after the text was typed over and not yet saved.
    #[gpui::test]
    fn what_was_read_before_does_not_hold_after_a_change(cx: &mut gpui::TestAppContext) {
        let d = std::env::temp_dir().join(format!("voltage-ui-stale-synth-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("tb.v"), "module tb;\n  initial $finish;\nendmodule\n").unwrap();
        cx.update(|cx| quarter_kit::settings::init("Voltage", &[], cx));
        let (v, cx) = cx.add_window_view(|window, cx| Volt::new(None, window, cx));
        v.update(cx, |v, cx| v.open_design(&d, cx));
        cx.run_until_parked();
        v.update(cx, |v, cx| {
            let k = v.chip.as_mut().expect("the design is open");
            k.synth = Some((Synthesis { result: SynthResult::Synthesized, target: Target::Generic, top: "tb".into(), counts: None, notes: vec![], said: String::new(), seconds: 0. }, k.design.sum));
            k.file.as_mut().expect("its file is in the editor").dirty = true;
            v.write_synth(As::Text, cx);
            assert!(v.notice.as_ref().is_some_and(|n| n.0.contains("changed after it was synthesized")), "{:?}", v.notice);
            // Signals picked for a bus are let go when other waves come.
            let w = Arc::new(Waves::table("Time (s),a\n0,0\n1,1\n2,0\n").unwrap());
            v.show_waves(w.clone(), cx);
            v.chip.as_mut().unwrap().bus = Some((Bus::Uart, vec![0]));
            v.show_waves(w, cx);
            assert!(v.chip.as_ref().unwrap().bus.is_none());
        });
        let _ = std::fs::remove_dir_all(&d);
    }
}
