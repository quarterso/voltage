//! The window of a serial line. Pick the port, and what the board says is there: its lines at the left, the numbers in
//! them as curves at the right. Nothing has to be changed in the firmware for that.

use std::collections::HashSet;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use futures_util::StreamExt;
use gpui::{App, Bounds, Context, Div, Entity, FocusHandle, FontWeight, Global, KeyDownEvent, Role, SharedString, Stateful, UniformListScrollHandle, Window, WindowBounds, WindowHandle, WindowOptions, div, prelude::*, px, size, uniform_list};
use quarter_kit::chart::{Chart, Curve, INKS};
use quarter_kit::input::{Input, InputEvent};
use quarter_kit::{BarState, Kind, button, c, card, icon, icon_button, message, scrollbar, theme_for};
use quarter_serial::Record;
use quarter_shell::theme::Theme;

struct Open(WindowHandle<Line>);

impl Global for Open {}

/// What the build knows, given before the window was there.
struct Pending(Option<Build>);

impl Global for Pending {}

/// Opens the window, or brings it to the front.
pub fn open(app: &'static str, app_id: &'static str, cx: &mut App) {
    open_then(app, app_id, cx, |_, _| {});
}

/// Opens the window, or brings it to the front, then does `then` in it.
fn open_then(app: &'static str, app_id: &'static str, cx: &mut App, then: impl FnOnce(&mut Line, &mut Context<Line>) + 'static) {
    if let Some(h) = cx.try_global::<Open>().map(|o| o.0)
        && h.update(cx, |s, w, cx| {
            s.look(cx);
            w.activate_window();
        })
        .is_ok()
    {
        let _ = h.update(cx, |s, _, cx| then(s, cx));
        return;
    }
    let bounds = Bounds::centered(None, size(px(1080.), px(680.)), cx);
    let options = WindowOptions { window_bounds: Some(WindowBounds::Windowed(bounds)), window_min_size: Some(size(px(720.), px(420.))), ..quarter_kit::window_options(&quarter_kit::tool_title("Serial line", app_id), app_id) };
    let opening = cx.open_window(options, move |window, cx| cx.new(|cx| Line::new(app, window, cx)));
    cx.spawn(async move |cx| match opening.await {
        Ok(h) => cx.update(|cx| {
            cx.set_global(Open(h));
            let _ = h.update(cx, |s, _, cx| then(s, cx));
        }),
        Err(e) => eprintln!("the window of the serial line did not open: {e}"),
    })
    .detach();
}

/// What an app knows of the firmware on the board, from its build: names for code addresses in a line, a fault in the
/// last lines, and what to do with that fault. Kernel gives it from the project's ELF; Voltage gives none.
pub struct Build {
    /// "firmware.elf", or "firmware.elf, not proven: older than the upload".
    pub about: String,
    /// Whether the names can be trusted for what the board runs now.
    pub proven: bool,
    pub name: Box<dyn Fn(&str) -> Vec<Named>>,
    pub fault: Box<dyn Fn(&[String]) -> Option<String>>,
    /// Whether the board runs this build: the build ID it printed against the ELF's. None for lines that print none.
    pub check: Box<dyn Fn(&[String]) -> Option<Check>>,
    /// What is said while no line has printed a build ID.
    pub unprinted: Check,
    pub analyze: Rc<dyn Fn(String, &mut App)>,
}

/// The answer to "is the ELF the build on the board": PASS, FAIL or Not checked, with the words that say why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Check {
    pub level: Level,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Pass,
    Fail,
    NotChecked,
}

impl Level {
    pub fn word(self) -> &'static str {
        match self {
            Level::Pass => "PASS",
            Level::Fail => "FAIL",
            Level::NotChecked => "Not checked",
        }
    }
}

/// What the window has found of the build on the board: the last build ID the board printed, held against the ELF, and how
/// far into the record it was looked for.
#[derive(Default)]
struct Seen {
    checked: Option<Check>,
    scanned: u64,
}

impl Seen {
    /// The build ID is printed once, at boot: only lines that came since the last look are read, and the last one wins.
    fn look(&mut self, b: &Build, record: &Record) {
        let end = record.gone + record.lines.len() as u64;
        let new: Vec<String> = record.lines.iter().skip(self.scanned.saturating_sub(record.gone) as usize).filter(|l| !l.ours && !l.mark).map(|l| l.text.clone()).collect();
        self.scanned = end;
        if let Some(k) = (b.check)(&new) {
            self.checked = Some(k);
        }
    }
}

/// The row under "Names from ..." that says whether the board runs that build. Drawn by the window and by its test.
pub fn check_row(t: &Theme, k: &Check) -> Stateful<Div> {
    let (ink, name) = match k.level {
        Level::Pass => (t.added_ink, "circle-check"),
        Level::Fail => (t.removed_ink, "circle-x"),
        Level::NotChecked => (t.changed_ink, "alert"),
    };
    div().id("build-check").role(Role::Status).aria_label(SharedString::from(format!("{}: {}", k.level.word(), k.text))).flex().flex_none().items_center().gap_1p5().px_3().py_1().text_size(px(11.5)).text_color(c(ink)).child(icon(name, 12., c(ink))).child(div().flex_1().min_w_0().child(format!("{}. {}", k.level.word(), k.text)))
}

/// One code address in a line, and its function and line in the build.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Named {
    pub at: std::ops::Range<usize>,
    pub text: String,
    pub unproven: bool,
}

/// Gives the window what the build knows, or takes it away. The names of the lines that are there are worked out again.
pub fn knows(build: Option<Build>, cx: &mut App) {
    // A window that is still opening takes it when it is there.
    let Some(h) = cx.try_global::<Open>().map(|o| o.0).filter(|h| h.update(cx, |_, _, _| ()).is_ok()) else {
        return cx.set_global(Pending(build));
    };
    let _ = h.update(cx, |s, _, cx| {
        s.given(build);
        cx.notify();
    });
}

/// The boards on USB of this computer. The serial ports built into a PC (ttyS0 and the others on Linux) are no board.
pub fn boards() -> Vec<String> {
    usb_ports()
}

/// Lets go of the port the window holds, so an upload can have it, and stops waiting for a board that fell off. Says so
/// in the window. Gives the port and its speed, or None when nothing was open and the awaited board is not there.
pub fn let_go(cx: &mut App) -> Option<(String, u32)> {
    let h = cx.try_global::<Open>()?.0;
    h.update(cx, |s, _, cx| s.hand_over(&listed(), cx)).ok().flatten()
}

/// Watches a board after an upload: opens the window, draws `mark` ("new firmware, 14:03, commit abc1234") under what
/// was there before, and opens `port` at `speed`. Without a port the person picks one, and the window says why.
pub fn watch(app: &'static str, app_id: &'static str, port: Option<String>, speed: u32, mark: Option<String>, cx: &mut App) {
    open_then(app, app_id, cx, move |s, cx| {
        s.speed = speed;
        let t = s.began.map_or(0., |b| b.elapsed().as_secs_f64());
        if let Some(m) = &mark {
            s.record.mark(t, m);
        }
        match port {
            Some(p) => {
                s.said = None;
                s.connect_keeping(p, cx);
            }
            None => {
                s.said = Some(if usb_ports().is_empty() { "No board is plugged in to watch. Plug the board in with a cable that carries data, then pick it".into() } else { "Several boards are plugged in and the upload did not say which it used. Pick its port".into() });
                s.look(cx);
                cx.notify();
            }
        }
    });
}

/// Watches a board right after an upload. The board starts anew then, and one with USB of its own goes off the bus and comes
/// back, some with another product number. So a port that is not there yet, or does not open yet, is waited for, and no error.
/// Without a port, and with no board there, it waits for the one that shows up.
pub fn watch_upload(app: &'static str, app_id: &'static str, port: Option<String>, speed: u32, mark: Option<String>, cx: &mut App) {
    open_then(app, app_id, cx, move |s, cx| s.follow(port, speed, mark, cx));
}

const SPEEDS: &[u32] = &[9600, 19_200, 38_400, 57_600, 74_880, 115_200, 230_400, 460_800, 921_600, 1_000_000, 2_000_000];
/// Seconds that are shown. The last one is all of it.
const SPANS: &[(f64, &str)] = &[(5., "5 s"), (30., "30 s"), (300., "5 min"), (f64::INFINITY, "All")];

/// What tells one USB device from another.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Usb {
    vid: u16,
    pid: u16,
    serial: Option<String>,
}

/// The device behind a port that was opened, so that the same one is opened again when it comes back.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Board {
    name: String,
    /// None for a port that is not on USB: only its name is known.
    usb: Option<Usb>,
    /// It was the only port of its device. A device with several ports has one identity for all of them.
    alone: bool,
    /// New firmware was just written, and it may show itself as another product: the name of the port is enough, and else the
    /// serial number.
    loose: bool,
}

impl Board {
    fn at(name: &str, all: &[(String, Option<Usb>)]) -> Option<Board> {
        let usb = all.iter().find(|p| p.0 == name)?.1.clone();
        let alone = all.iter().filter(|p| p.1 == usb).count() == 1;
        Some(Board { name: name.into(), usb, alone, loose: false })
    }

    /// The board that an upload was just for. `known` is what the window knew of it before.
    fn uploaded(name: String, known: Option<Board>) -> Board {
        let known = known.filter(|k| k.name == name);
        Board { name, alone: known.as_ref().is_some_and(|k| k.alone), usb: known.and_then(|k| k.usb), loose: true }
    }

    /// The first board that shows up, when none is there. It has no name yet.
    fn any() -> Board {
        Board { name: String::new(), usb: None, alone: false, loose: true }
    }

    /// The port this board is on now. Under its old name the device has to be the same one. Another name is taken only
    /// when a serial number says that it is this board.
    fn find(&self, all: &[(String, Option<Usb>)]) -> Option<String> {
        if self.name.is_empty() {
            let mut boards = all.iter().filter(|p| p.1.is_some());
            return match (boards.next(), boards.next()) {
                (Some(p), None) => Some(p.0.clone()),
                _ => None,
            };
        }
        if all.iter().any(|p| p.0 == self.name && (self.loose || p.1 == self.usb)) {
            return Some(self.name.clone());
        }
        let serial = self.usb.as_ref().filter(|_| self.alone)?.serial.as_ref()?;
        let is = |u: &Option<Usb>| if self.loose { u.as_ref().is_some_and(|u| u.serial.as_ref() == Some(serial)) } else { *u == self.usb };
        let mut same = all.iter().filter(|p| is(&p.1));
        match (same.next(), same.next()) {
            (Some(p), None) => Some(p.0.clone()),
            _ => None,
        }
    }
}

/// The ports that are there now, each with its device.
fn listed() -> Vec<(String, Option<Usb>)> {
    serialport::available_ports().unwrap_or_default().into_iter().filter(|p| !p.port_name.contains("/tty.")).map(|p| match p.port_type {
        serialport::SerialPortType::UsbPort(u) => (p.port_name, Some(Usb { vid: u.vid, pid: u.pid, serial: u.serial_number })),
        _ => (p.port_name, None),
    }).collect()
}

/// How often a board that fell off is looked for. What it prints before its port is open again is lost, so not seldom.
const LOOK_AGAIN: Duration = Duration::from_millis(200);
/// A port that says nothing for so long is looked for in the list: some drivers go on without an error when the board is
/// pulled out.
const QUIET: Duration = Duration::from_secs(2);
/// How long after an upload a board may still go off the bus and come back as another product.
const RESTARTS: Duration = Duration::from_secs(10);
/// How long a board may take nothing of what is sent, until the rest is given up.
const TAKES: Duration = Duration::from_secs(3);

enum News {
    /// The port is open, and this is the device on it.
    Opened(Option<Board>),
    Bytes(f64, Vec<u8>),
    /// Something for the person, while the port stays open.
    Said(String),
    Gone(String),
}

enum Wish {
    Bytes(Vec<u8>),
    /// Starts the board anew, over the two lines that boards use for that.
    Reset,
}

struct Port {
    stop: Arc<AtomicBool>,
    to: mpsc::Sender<Wish>,
    began: Instant,
    name: String,
    /// The device on it, once it is open. A port that has one is waited for when it is lost.
    board: Option<Board>,
    /// It is being opened again by itself, and is not open yet.
    again: bool,
}

impl Drop for Port {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

pub struct Line {
    _app: &'static str,
    /// The window's own hold of the keyboard.
    focus: FocusHandle,
    theme: Theme,
    /// Name, and what is behind it.
    ports: Vec<(String, String)>,
    speed: u32,
    open: Option<Port>,
    record: Record,
    chart: Entity<Chart>,
    off: HashSet<String>,
    span: usize,
    write: Entity<Input>,
    /// What goes behind each line that is sent.
    end: usize,
    /// The list stays where it is, so a line can be read.
    still: bool,
    scroll: UniformListScrollHandle,
    bar: Entity<BarState>,
    said: Option<String>,
    drawn: Instant,
    /// When the log began: lines kept over an upload go on counting from it.
    began: Option<Instant>,
    build: Option<Build>,
    /// Names of the code addresses in a line, by its number since the log began. Worked out once, when it is first drawn.
    names: std::collections::HashMap<u64, Rc<Vec<Named>>>,
    /// A fault the board printed, as text for a crash page, and when the log was last looked at for one.
    fault: Option<String>,
    looked: Option<Instant>,
    /// The last build ID the board printed, held against the ELF; and how far into the record it was looked for.
    seen: Seen,
    fault_due: bool,
    /// The number of the first line that the board on the port now can have printed. The build check starts there.
    since: u64,
    /// The list of boards is asked for while the log of the last one is kept.
    picking: bool,
    /// The board that fell off and is looked for.
    waiting: Option<Board>,
    /// Why its port did not open when it was there again.
    trouble: Option<String>,
    /// The board that was let go for an upload.
    last: Option<Board>,
    /// When the last upload to the board on the port ended.
    fresh: Option<Instant>,
    /// Counts the waits, so that the look of an older one ends.
    waits: u64,
}

const ENDS: &[(&str, &str)] = &[("\\n", "\n"), ("\\r\\n", "\r\n"), ("\\r", "\r"), ("none", "")];

/// The ports of this computer. Those that are no board are left out where the system says so.
/// A number beside its name: four digits behind the point, and a small one is not shown as nothing.
fn short(v: f64) -> String {
    if v != 0. && v.abs() < 1e-3 {
        return format!("{v:.3e}");
    }
    let s = format!("{v:.4}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

fn usb_ports() -> Vec<String> {
    serialport::available_ports().unwrap_or_default().into_iter().filter(|p| !p.port_name.contains("/tty.") && matches!(p.port_type, serialport::SerialPortType::UsbPort(_))).map(|p| p.port_name).collect()
}

fn ports() -> Vec<(String, String)> {
    let mut v: Vec<(String, String, bool)> = serialport::available_ports().unwrap_or_default().into_iter().filter(|p| !p.port_name.contains("/tty.")).map(|p| match p.port_type {
        serialport::SerialPortType::UsbPort(u) => (p.port_name, u.product.or(u.manufacturer).unwrap_or_else(|| format!("USB {:04x}:{:04x}", u.vid, u.pid)), true),
        serialport::SerialPortType::BluetoothPort => (p.port_name, "Bluetooth".into(), false),
        _ => (p.port_name, String::new(), false),
    }).collect();
    // Boards on USB first: that is what people look for.
    v.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| a.0.cmp(&b.0)));
    v.into_iter().map(|p| (p.0, p.1)).collect()
}

/// Writes a little of what waits to be sent. A board that does not read makes this end early and is no error: the rest waits.
/// True: some of it went out.
fn write_some(p: &mut impl Write, out: &mut Vec<u8>) -> std::io::Result<bool> {
    let mut some = false;
    // Small parts, since a port that has room for a little can hold the thread until it has taken all of a large one. And not
    // too many at once, so that what the board says is read in between.
    for _ in 0..16 {
        if out.is_empty() {
            break;
        }
        match p.write(&out[..out.len().min(64)]) {
            Ok(0) => break,
            Ok(n) => {
                out.drain(..n);
                some = true;
            }
            Err(e) if matches!(e.kind(), std::io::ErrorKind::TimedOut | std::io::ErrorKind::Interrupted | std::io::ErrorKind::WouldBlock) => break,
            Err(e) => return Err(e),
        }
    }
    Ok(some)
}

fn run(name: &str, speed: u32, began: Instant, stop: &AtomicBool, wishes: &mpsc::Receiver<Wish>, tell: &futures_channel::mpsc::UnboundedSender<News>) -> Result<(), String> {
    // After a change of the speed, the one before may hold the port for a moment.
    let until = Instant::now() + Duration::from_millis(600);
    let opened = loop {
        match serialport::new(name, speed).timeout(Duration::from_millis(20)).open() {
            Err(_) if Instant::now() < until && !stop.load(Ordering::Relaxed) => std::thread::sleep(Duration::from_millis(30)),
            r => break r,
        }
    };
    let mut p = opened.map_err(|e| match e.kind() {
        serialport::ErrorKind::NoDevice => format!("{name} is not there, or another program holds it"),
        serialport::ErrorKind::Io(std::io::ErrorKind::PermissionDenied) => format!("{name} may not be opened. On Linux, your user has to be in the group dialout"),
        _ => format!("{name} did not open: {e}"),
    })?;
    // Let go of while it was opening: the lines of the board are not touched.
    if stop.load(Ordering::Relaxed) {
        return Ok(());
    }
    // Both lines up: boards with USB of their own need it, and those that restart over them stay awake.
    let _ = p.write_data_terminal_ready(true);
    let _ = p.write_request_to_send(true);
    let board = Board::at(name, &listed());
    // A port that no list has, such as the one of an emulator, cannot be missed in it.
    let is_listed = board.is_some();
    let _ = tell.unbounded_send(News::Opened(board));
    let mut b = vec![0u8; 16_384];
    let (mut out, mut took, mut heard) = (Vec::<u8>::new(), Instant::now(), Instant::now());
    while !stop.load(Ordering::Relaxed) {
        while let Ok(w) = wishes.try_recv() {
            match w {
                Wish::Bytes(b) => {
                    if out.is_empty() {
                        took = Instant::now();
                    }
                    out.extend(b);
                }
                Wish::Reset => {
                    let _ = p.write_data_terminal_ready(false);
                    std::thread::sleep(Duration::from_millis(100));
                    let _ = p.write_data_terminal_ready(true);
                }
            }
        }
        // A firmware that is busy, or never reads its line, takes nothing. That ends the sending and not the listening.
        if !out.is_empty() {
            if write_some(&mut p, &mut out).map_err(|e| format!("{name} is gone: {e}"))? {
                took = Instant::now();
            } else if took.elapsed() > TAKES {
                let _ = tell.unbounded_send(News::Said(format!("The board took nothing for {} seconds, so the last {} bytes were not sent. It may not read this line", TAKES.as_secs(), out.len())));
                out.clear();
            }
        }
        match p.read(&mut b) {
            Ok(0) => return Err(format!("{name} is gone")),
            Ok(n) => {
                heard = Instant::now();
                if tell.unbounded_send(News::Bytes(began.elapsed().as_secs_f64(), b[..n].to_vec())).is_err() {
                    return Ok(());
                }
            }
            Err(e) if matches!(e.kind(), std::io::ErrorKind::TimedOut | std::io::ErrorKind::Interrupted | std::io::ErrorKind::WouldBlock) => {
                if is_listed && heard.elapsed() > QUIET {
                    heard = Instant::now();
                    if serialport::available_ports().is_ok_and(|all| all.iter().all(|p| p.port_name != name)) {
                        return Err(format!("{name} is gone. Was it pulled out?"));
                    }
                }
            }
            Err(_) => return Err(format!("{name} is gone. Was it pulled out?")),
        }
    }
    Ok(())
}

impl Line {
    fn new(app: &'static str, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let theme = theme_for(window, cx);
        let chart = cx.new(|cx| Chart::new(theme.clone(), cx));
        let write = cx.new(|cx| Input::new("Write to the board", theme.clone(), cx));
        cx.subscribe_in(&write, window, |s: &mut Self, _, e: &InputEvent, w, cx| match e {
            InputEvent::Enter { .. } => s.send(cx),
            InputEvent::Escape => w.focus(&s.focus, cx),
            _ => {}
        })
        .detach();
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        quarter_kit::keep_focus(&focus, window, cx);
        cx.observe_window_appearance(window, |s, w, cx| {
            let t = theme_for(w, cx);
            s.theme = t.clone();
            s.write.update(cx, |i, _| i.theme = t.clone());
            s.chart.update(cx, |h, cx| {
                h.theme = t;
                cx.notify();
            });
            cx.notify();
        })
        .detach();
        // Boards come and go while the window is open. It looks only when it is in front and nothing is open.
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(2)).await;
                let Ok(busy) = this.update(cx, |s, _| s.open.is_some()) else { return };
                if busy {
                    continue;
                }
                let found = cx.background_spawn(async { ports() }).await;
                let there = this.update(cx, |s, cx| if s.ports != found { s.ports = found; cx.notify() });
                if there.is_err() {
                    return;
                }
            }
        })
        .detach();
        let build = cx.try_global::<Pending>().is_some().then(|| cx.remove_global::<Pending>().0).flatten();
        let mut s = Line { _app: app, focus, theme, ports: vec![], speed: 115_200, open: None, record: Record::default(), chart, off: HashSet::new(), span: 1, write, end: 0, still: false, scroll: UniformListScrollHandle::new(), bar: BarState::new(cx), said: None, drawn: Instant::now(), began: None, build, names: Default::default(), fault: None, looked: None, seen: Seen::default(), fault_due: false, since: 0, picking: false, waiting: None, trouble: None, last: None, fresh: None, waits: 0 };
        s.look(cx);
        s
    }

    fn look(&mut self, cx: &mut Context<Self>) {
        let work = cx.background_spawn(async { ports() });
        cx.spawn(async move |this, cx| {
            let found = work.await;
            this.update(cx, |s, cx| {
                s.ports = found;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Opens the port and goes on with the lines that are there, on the same clock.
    fn connect_keeping(&mut self, name: String, cx: &mut Context<Self>) {
        self.connect(name, None, cx);
    }

    /// `back` is the board that was waited for, when the window opens its port again by itself.
    fn connect(&mut self, name: String, back: Option<Board>, cx: &mut Context<Self>) {
        self.open = None;
        self.waiting = None;
        self.picking = false;
        // The board may be in the middle of a line: the numbers of the first one are no points. What the port before left
        // without an end stays in the log.
        self.record.ended();
        self.record.listening_began();
        let (tell, mut news) = futures_channel::mpsc::unbounded();
        let (to, wishes) = mpsc::channel();
        let began = *self.began.get_or_insert_with(Instant::now);
        let stop = Arc::new(AtomicBool::new(false));
        let (flag, port, speed) = (stop.clone(), name.clone(), self.speed);
        std::thread::spawn(move || {
            let out = run(&port, speed, began, &flag, &wishes, &tell);
            let _ = tell.unbounded_send(News::Gone(out.err().unwrap_or_default()));
        });
        let again = back.is_some();
        let board = back.map(|b| Board { name: name.clone(), ..b });
        self.open = Some(Port { stop: stop.clone(), to, began, name, board, again });
        cx.spawn(async move |this, cx| {
            while let Some(n) = news.next().await {
                let mut all = vec![n];
                // Everything that waits is taken at once, so a fast board does not make a picture for each piece.
                while let Ok(n) = news.try_recv() {
                    all.push(n);
                }
                let ok = this.update(cx, |s, cx| {
                    // An older port has nothing to say any more.
                    if !s.open.as_ref().is_some_and(|o| Arc::ptr_eq(&o.stop, &stop)) {
                        return false;
                    }
                    for n in all {
                        match n {
                            News::Opened(board) => s.opened(board),
                            News::Bytes(t, b) => s.record.take(t, &b),
                            News::Said(words) => s.said = Some(words),
                            News::Gone(why) => s.lost(why, cx),
                        }
                    }
                    if s.looked.is_none_or(|l| l.elapsed() > Duration::from_millis(300)) {
                        s.find_fault();
                    } else if !s.fault_due {
                        // The last lines of a fault may come just after a look: look once more when they have come.
                        s.fault_due = true;
                        cx.spawn(async move |this, cx| {
                            cx.background_executor().timer(Duration::from_millis(350)).await;
                            this.update(cx, |s, cx| {
                                s.fault_due = false;
                                s.find_fault();
                                cx.notify();
                            })
                            .ok();
                        })
                        .detach();
                    }
                    if !s.still {
                        s.scroll.scroll_to_item(s.rows().saturating_sub(1), gpui::ScrollStrategy::Bottom);
                    }
                    if s.drawn.elapsed() > Duration::from_millis(60) || s.open.is_none() {
                        s.draw(cx);
                    }
                    cx.notify();
                    true
                });
                if !matches!(ok, Ok(true)) {
                    return;
                }
                cx.background_executor().timer(Duration::from_millis(16)).await;
            }
        })
        .detach();
        cx.notify();
    }

    /// What `watch_upload` does in the window.
    fn follow(&mut self, port: Option<String>, speed: u32, mark: Option<String>, cx: &mut Context<Self>) {
        self.speed = speed;
        let t = self.began.map_or(0., |b| b.elapsed().as_secs_f64());
        if let Some(m) = &mark {
            self.record.mark(t, m);
        }
        (self.said, self.trouble) = (None, None);
        let known = self.last.take();
        self.fresh = Some(Instant::now());
        match port {
            Some(p) => {
                let board = Board::uploaded(p, known);
                self.connect(board.name.clone(), Some(board), cx);
            }
            None if usb_ports().is_empty() => {
                self.open = None;
                self.picking = false;
                self.wait_for(Board::any(), cx);
            }
            None => {
                self.said = Some("Several boards are plugged in and the upload did not say which it used. Pick its port".into());
                self.look(cx);
                cx.notify();
            }
        }
    }

    fn opened(&mut self, board: Option<Board>) {
        let Some(o) = &mut self.open else { return };
        self.trouble = None;
        if o.again && o.board.as_ref().is_some_and(|b| b.loose) {
            // What it is after the upload is only known now.
            (o.again, o.board, self.said) = (false, board, None);
        } else if o.again {
            // The board keeps what was known of it when it was first opened.
            o.again = false;
            self.said = Some(format!("Connected to {} again", o.name));
        } else {
            o.board = board;
        }
    }

    /// The port ended by itself. A board that had been open is waited for.
    fn lost(&mut self, why: String, cx: &mut Context<Self>) {
        self.record.ended();
        let (board, again) = self.open.take().map_or((None, false), |mut o| (o.board.take(), o.again));
        match board {
            Some(mut b) if !why.is_empty() => {
                // The port can open once more before the board restarts, still as the product that its bootloader is.
                b.loose |= self.fresh.is_some_and(|f| f.elapsed() < RESTARTS);
                self.said = None;
                // It was there and did not open: the person has to know why, when another program holds it.
                self.trouble = again.then_some(why);
                self.wait_for(b, cx);
            }
            _ => self.said = (!why.is_empty()).then_some(why),
        }
    }

    /// Looks for the board now and then, until it is back, the wait is called off or the window is closed.
    fn wait_for(&mut self, board: Board, cx: &mut Context<Self>) {
        self.waiting = Some(board);
        self.waits += 1;
        let turn = self.waits;
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(LOOK_AGAIN).await;
                let Ok(true) = this.update(cx, |s, _| s.waits == turn && s.waiting.is_some()) else { return };
                let found = cx.background_spawn(async { listed() }).await;
                if this.update(cx, |s, cx| s.come_back(turn, &found, cx)).is_err() {
                    return;
                }
            }
        })
        .detach();
        cx.notify();
    }

    /// Opens the awaited board when it is among the ports. Not while the list of boards is up: the person is choosing.
    fn come_back(&mut self, turn: u64, found: &[(String, Option<Usb>)], cx: &mut Context<Self>) {
        if turn != self.waits || self.picking {
            return;
        }
        let Some(name) = self.waiting.as_ref().and_then(|b| b.find(found)) else { return };
        let board = self.waiting.take();
        self.connect(name, board, cx);
    }

    /// The board that is waited for, also while its port is being opened again.
    fn awaited(&self) -> Option<&Board> {
        self.waiting.as_ref().or_else(|| self.open.as_ref().filter(|o| o.again).and_then(|o| o.board.as_ref()))
    }

    /// The one line over the window: what was last said, else that a board is waited for.
    fn told(&self) -> Option<String> {
        self.said.clone().or_else(|| {
            self.awaited().map(|b| match &self.trouble {
                Some(why) => format!("{}. It is tried again until it opens", why.trim_end_matches('.')),
                None if b.name.is_empty() => "Waiting for the board to show up".into(),
                None if b.loose => format!("Waiting for {} after the upload", b.name),
                None => format!("{} is gone. Waiting for it to come back", b.name),
            })
        })
    }

    /// What `let_go` does in the window. `now` is the ports that are there.
    fn hand_over(&mut self, now: &[(String, Option<Usb>)], cx: &mut Context<Self>) -> Option<(String, u32)> {
        let name = match (self.awaited(), &self.open) {
            (Some(b), _) => b.find(now),
            (None, Some(o)) => Some(o.name.clone()),
            (None, None) => return None,
        };
        let board = self.awaited().or_else(|| self.open.as_ref().and_then(|o| o.board.as_ref())).cloned();
        self.close(cx);
        self.last = board;
        self.said = Some(name.as_ref().map_or_else(|| "Stopped waiting for the board, for the upload".into(), |n| format!("Let go of {n} for the upload")));
        name.map(|n| (n, self.speed))
    }

    /// Disconnect: the port is let go, and no board is waited for.
    fn close(&mut self, cx: &mut Context<Self>) {
        self.open = None;
        (self.waiting, self.trouble, self.last, self.fresh) = (None, None, None, None);
        self.record.ended();
        self.draw(cx);
        cx.notify();
    }

    /// Drops what was worked out from the lines: the build check, the names in them and the fault. Called wherever the
    /// record is replaced, so nothing said about the old lines stays.
    fn forget(&mut self) {
        self.since = 0;
        self.seen = Seen::default();
        self.names.clear();
        self.fault = None;
    }

    /// Takes what the build knows. Everything that was worked out with the one before is worked out again.
    fn given(&mut self, build: Option<Build>) {
        self.build = build;
        self.names.clear();
        self.fault = None;
        self.seen = Seen { checked: None, scanned: self.since };
        self.find_fault();
    }

    /// The Clear button: the lines and the curves go.
    fn clear(&mut self, cx: &mut Context<Self>) {
        self.record = Record::default();
        self.began = None;
        self.forget();
        self.draw(cx);
        cx.notify();
    }

    /// The "Pick a board" button, after a port has gone: the list of boards again. The log stays until Clear, since the
    /// board that fell off may have said why.
    fn pick_board(&mut self, cx: &mut Context<Self>) {
        self.picking = true;
        self.look(cx);
        cx.notify();
    }

    /// A board picked from the list. Lines that are there stay.
    fn pick(&mut self, name: String, cx: &mut Context<Self>) {
        (self.said, self.trouble, self.fresh) = (None, None, None);
        if self.record.lines.is_empty() {
            self.record = Record::default();
            self.began = None;
            self.forget();
        } else {
            // It may be another board: what was printed before says nothing of the build on this one.
            self.since = self.record.gone + self.record.lines.len() as u64;
            self.seen = Seen { checked: None, scanned: self.since };
        }
        self.connect_keeping(name, cx);
    }

    /// A speed chip. The speed that is picked already changes nothing.
    fn set_speed(&mut self, speed: u32, cx: &mut Context<Self>) {
        if speed == self.speed {
            return;
        }
        self.speed = speed;
        // A port that is open is opened again at the other speed. The log stays. A board that is waited for is opened at
        // the new speed when it comes.
        if let Some((name, back)) = self.open.as_ref().map(|o| (o.name.clone(), o.board.clone().filter(|_| o.again))) {
            self.said = None;
            self.connect(name, back, cx);
        }
        cx.notify();
    }

    fn send(&mut self, cx: &mut Context<Self>) {
        let Some(o) = self.open.as_ref().filter(|o| !o.again) else {
            // The text stays in its field.
            self.said = Some("Nothing was sent: no board is connected".into());
            return cx.notify();
        };
        let text = self.write.read(cx).text().to_string();
        let _ = o.to.send(Wish::Bytes(format!("{text}{}", ENDS[self.end].1).into_bytes()));
        self.record.sent(o.began.elapsed().as_secs_f64(), &text);
        self.write.update(cx, |i, cx| i.set("", cx));
        cx.notify();
    }

    fn draw(&mut self, cx: &mut Context<Self>) {
        self.drawn = Instant::now();
        let end = self.record.channels.iter().filter_map(|x| x.t.back().copied()).fold(0., f64::max);
        let from = end - SPANS[self.span].0;
        let curves: Vec<Curve> = self.record.channels.iter().enumerate().filter(|(_, x)| !self.off.contains(&x.name)).map(|(i, x)| {
            let a = x.t.partition_point(|t| *t < from);
            // More points than pixels are no better picture.
            let step = ((x.t.len() - a) / 40_000).max(1);
            let take = |v: &std::collections::VecDeque<f64>| Rc::new(v.iter().skip(a).step_by(step).copied().collect::<Vec<f64>>());
            Curve { name: x.name.clone().into(), unit: "", ink: c(INKS[i % INKS.len()]), x: take(&x.t), y: take(&x.v), run: 0, dashed: false }
        }).collect();
        let live = self.open.is_some();
        self.chart.update(cx, |h, cx| {
            let other = h.curves.len() != curves.len();
            h.curves = curves;
            (h.axis, h.axis_unit) = ("time".into(), "s");
            if live || other {
                h.fit(cx);
            }
            cx.notify();
        });
    }

    fn keep(&mut self, cx: &mut Context<Self>) {
        let text = self.record.csv();
        let rx = cx.prompt_for_new_path(&quarter_kit::save::dir(None), Some("serial.csv"));
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(f))) = rx.await else { return };
            let f = quarter_kit::save::with_extension(f, "csv");
            quarter_kit::save::used(&f);
            this.update(cx, |s, cx| {
                s.said = Some(std::fs::write(&f, text).map_or_else(|e| format!("It was not written: {e}"), |()| format!("Wrote {}", f.display())));
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Looks for a fault in the last lines the board printed.
    fn find_fault(&mut self) {
        self.looked = Some(Instant::now());
        let Some(b) = &self.build else { return self.fault = None };
        let from = self.record.lines.len().saturating_sub(80);
        let last: Vec<String> = self.record.lines.iter().skip(from).filter(|l| !l.ours && !l.mark).map(|l| l.text.clone()).collect();
        self.fault = (b.fault)(&last);
        self.seen.look(b, &self.record);
    }

    /// The names in line `i` of the record, worked out once.
    fn names_of(&mut self, i: usize) -> Option<Rc<Vec<Named>>> {
        let b = self.build.as_ref()?;
        let key = self.record.gone + i as u64;
        if let Some(n) = self.names.get(&key) {
            return Some(n.clone());
        }
        let l = self.record.lines.get(i)?;
        let n = Rc::new(if l.ours || l.mark { vec![] } else { (b.name)(&l.text) });
        if self.names.len() > 20_000 {
            self.names.clear();
        }
        self.names.insert(key, n.clone());
        Some(n)
    }

    /// The lines as text, as they stand in the window.
    fn keep_log(&mut self, cx: &mut Context<Self>) {
        let text = self.record.text();
        let rx = cx.prompt_for_new_path(&quarter_kit::save::dir(None), Some("serial.log"));
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(f))) = rx.await else { return };
            let f = quarter_kit::save::with_extension(f, "log");
            quarter_kit::save::used(&f);
            this.update(cx, |s, cx| {
                s.said = Some(std::fs::write(&f, text).map_or_else(|e| format!("It was not written: {e}"), |()| format!("Wrote {}", f.display())));
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn copy_log(&mut self, cx: &mut Context<Self>) {
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(self.record.text()));
        self.said = Some(format!("Copied {} lines", self.rows()));
        cx.notify();
    }

    fn hold(&mut self, cx: &mut Context<Self>) {
        self.still = !self.still;
        cx.notify();
    }

    /// Tab and the arrows go over the controls. With Cmd on a Mac and Ctrl elsewhere: S saves the log, L goes to the line
    /// that is written to the board, K clears, W closes the window, and C copies the log when no text has the keyboard.
    /// Space holds the log or lets it follow, and Escape gives the keyboard back to the window.
    fn key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if quarter_kit::tab_moves(e, window, cx) {
            return;
        }
        let (k, home) = (&e.keystroke, self.focus.is_focused(window));
        let (main, some) = (quarter_kit::hands::main_key(k) && !k.modifiers.shift && !k.modifiers.alt, self.rows() > 0);
        match k.key.as_str() {
            "escape" if home => {
                self.said = None;
                self.picking = false;
            }
            "escape" => window.focus(&self.focus, cx),
            "space" if home && !k.modifiers.modified() && some => self.hold(cx),
            "s" if main && some => self.keep_log(cx),
            "c" if main && some => self.copy_log(cx),
            "k" if main => self.clear(cx),
            "l" if main && self.open.is_some() => window.focus(&gpui::Focusable::focus_handle(self.write.read(cx), cx), cx),
            "w" if main => quarter_kit::titlebar::close(window, cx),
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }

    // ---------- drawing

    fn chip(&self, id: impl Into<SharedString>, name: impl Into<SharedString>, on: bool) -> Stateful<Div> {
        let t = &self.theme;
        let name = name.into();
        quarter_kit::reach(t, div().id(id.into())).role(Role::RadioButton).aria_label(name.clone()).aria_selected(on).flex().flex_none().items_center().h(px(25.)).px_2().rounded_md().cursor_pointer().text_size(px(12.)).when(on, |d| d.bg(c(t.action_soft)).text_color(c(t.action_soft_ink)).font_weight(FontWeight::MEDIUM)).when(!on, |d| d.text_color(c(t.ink_2)).hover(|h| h.bg(c(t.surface_hover)))).child(name)
    }

    /// The rows of the log: its lines, and behind them what has no end yet.
    fn rows(&self) -> usize {
        self.record.lines.len() + usize::from(!self.record.open().is_empty())
    }

    fn lines(&self, cx: &Context<Self>) -> Div {
        let t = self.theme.clone();
        let n = self.rows();
        let list = uniform_list("lines", n, cx.processor(move |s, range: std::ops::Range<usize>, _, _| {
            let named: Vec<_> = range.clone().map(|i| s.names_of(i)).collect();
            let t = &s.theme;
            range.zip(named).filter_map(|(i, named)| {
                let named = named.filter(|n| !n.is_empty());
                let Some(l) = s.record.lines.get(i) else {
                    // A prompt, a question, or a message that stopped half way.
                    let open = s.record.open();
                    return (!open.is_empty()).then(|| div().debug_selector(|| "open-line".into()).flex().w_full().items_center().h(px(19.)).px_3().gap_3().font_family(t.font_mono).text_size(px(12.)).child(div().flex_none().w(px(62.)).text_color(c(t.ink_3)).child(format!("{:.3}", s.record.open_t()))).child(div().flex_1().min_w_0().truncate().text_color(c(t.ink)).child(open)));
                };
                let low = l.text.to_lowercase();
                if l.mark {
                    return Some(div().flex().w_full().items_center().h(px(19.)).px_3().gap_3().bg(c(t.action_soft)).font_family(t.font_mono).text_size(px(12.)).child(div().flex_none().w(px(62.)).text_color(c(t.ink_3)).child(format!("{:.3}", l.t))).child(icon("arrow-up-from-dot", 12., c(t.action_soft_ink))).child(div().flex_1().min_w_0().truncate().font_weight(FontWeight::SEMIBOLD).text_color(c(t.action_soft_ink)).child(l.text.clone())));
                }
                let ink = if l.ours { t.action } else if low.contains("error") || low.starts_with("e (") || low.contains("panic") || low.contains("guru meditation") { t.removed_ink } else if low.contains("warn") || low.starts_with("w (") { t.changed_ink } else { t.ink };
                Some(div().flex().w_full().items_center().h(px(19.)).px_3().gap_3().font_family(t.font_mono).text_size(px(12.)).child(div().flex_none().w(px(62.)).text_color(c(t.ink_3)).child(format!("{:.3}", l.t))).child(div().flex_1().min_w_0().truncate().text_color(c(ink)).child(if l.ours { format!("> {}", l.text) } else { l.text.clone() }))
                    .children(named.map(|n| {
                        let unproven = n.iter().any(|x| x.unproven);
                        let words = n.iter().map(|x| x.text.as_str()).collect::<Vec<_>>().join("; ");
                        div().flex().flex_none().max_w(px(380.)).items_center().gap_1p5().px_1p5().rounded_sm().bg(c(t.surface_sunken)).text_color(c(t.ink_2))
                            .child(div().min_w_0().truncate().child(words))
                            .when(unproven, |d| d.child(div().flex_none().text_color(c(t.changed_ink)).child("not proven")))
                    })))
            }).collect::<Vec<_>>()
        })).track_scroll(&self.scroll).size_full();
        div().relative().flex_1().min_h_0().child(list).child(scrollbar(&t, &self.bar, self.scroll.0.borrow().base_handle.clone()))
    }
}

impl Render for Line {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme.clone();
        let live = self.open.as_ref().filter(|o| !o.again).map(|o| o.name.clone());
        let waiting = self.awaited().is_some();
        let bar = div().flex().flex_1().min_w_0().items_center().gap_2().px_2().child(icon("terminal", 15., c(t.action))).child(div().font_weight(FontWeight::SEMIBOLD).child(live.clone().map_or("Serial line".to_string(), |n| format!("{n}, {} baud", self.speed)))).child(div().flex_1()).into_any_element();
        let speeds = div().flex().flex_wrap().gap_1().children(SPEEDS.iter().map(|s| self.chip(format!("speed {s}"), s.to_string(), *s == self.speed).on_click(cx.listener(move |l, _, _, cx| l.set_speed(*s, cx)))));
        let closable = self.said.is_some();
        let said = self.told().map(|s| div().flex().flex_none().items_center().gap_2().px_3().py_2().rounded_lg().bg(c(t.changed_bg)).text_color(c(t.changed_ink)).child(icon("info", 14., c(t.changed_edge))).child(div().flex_1().child(format!("{s}."))).children(closable.then(|| icon_button(&t, "said-x", "x", "Close", false, cx.listener(|s, _, _, cx| {
            s.said = None;
            cx.notify();
        })))));
        let body = if live.is_none() && (self.picking || (self.record.lines.is_empty() && !waiting)) {
            let rows = self.ports.iter().enumerate().map(|(i, (name, about))| {
                let to = name.clone();
                quarter_kit::reach(&t, div().id(("port", i))).role(Role::Button).aria_label(SharedString::from(name.clone())).flex().items_center().gap_3().w(px(420.)).px_3().py_2().rounded_lg().border_1().border_color(gpui::transparent_black()).bg(c(t.surface)).cursor_pointer().hover(|h| h.bg(c(t.surface_hover)).border_color(c(t.action))).child(icon("cpu", 18., c(t.action))).child(div().flex_1().min_w_0().child(div().truncate().font_weight(FontWeight::MEDIUM).child(if about.is_empty() { name.clone() } else { about.clone() })).child(div().truncate().text_size(px(12.)).text_color(c(t.ink_3)).child(name.clone()))).on_click(cx.listener(move |s, _, _, cx| s.pick(to.clone(), cx)))
            });
            card(&t).flex().flex_col().flex_1().min_h_0().items_center().justify_center().gap_2()
                .child(if self.ports.is_empty() { div().child(message(&t, "cpu", "No board is here", &["Plug one in with a cable that carries data. It shows up by itself.".into()], None)) } else { div().pb_2().text_size(px(16.)).font_weight(FontWeight::SEMIBOLD).child("Which board?") })
                .children(rows)
                .child(div().pt_3().text_size(px(12.)).text_color(c(t.ink_3)).child("Speed in baud")).child(div().max_w(px(520.)).child(speeds))
                .children((!self.record.lines.is_empty() || waiting).then(|| div().flex().flex_col().items_center().gap_1().pt_3()
                    .child(div().text_size(px(12.)).text_color(c(t.ink_3)).child("The log stays. New lines go under it."))
                    .child(button(&t, "back", "Back to the log", None, Kind::Quiet, cx.listener(|s, _, _, cx| {
                        s.picking = false;
                        cx.notify();
                    })))))
        } else {
            let fault = self.fault.clone().filter(|_| self.build.is_some()).map(|text| {
                div().flex().flex_none().items_center().gap_2().m_2().px_3().py_2().rounded_lg().bg(c(t.removed_bg)).text_color(c(t.removed_ink))
                    .child(icon("alert", 14., c(t.removed_ink)))
                    .child(div().flex_1().min_w_0().child("The board printed a fault."))
                    .child(button(&t, "analyze", "Analyze this fault", Some("bug"), Kind::Quiet, cx.listener(move |s, _, _, cx| {
                        if let Some(b) = &s.build {
                            (b.analyze.clone())(text.clone(), cx);
                            s.said = Some("Opened in Kernel's crash page".into());
                            cx.notify();
                        }
                    })))
            });
            let about = self.build.as_ref().map(|b| div().flex().flex_none().items_center().gap_1p5().px_3().py_1().text_size(px(11.5)).text_color(c(if b.proven { t.ink_3 } else { t.changed_ink })).child(icon("cpu", 12., c(if b.proven { t.ink_3 } else { t.changed_ink }))).child(format!("Names from {}", b.about)));
            let check = self.build.as_ref().map(|b| check_row(&t, &self.seen.checked.clone().unwrap_or_else(|| b.unprinted.clone())));
            let left = card(&t).flex().flex_col().flex_1().min_w_0().min_h_0()
                .children(about)
                .children(check)
                .children(fault)
                .child(self.lines(cx))
                .child(div().flex().flex_none().items_center().gap_1().p_2().border_t_1().border_color(gpui::transparent_black())
                    .child(div().flex().flex_1().min_w_0().items_center().h(px(30.)).px_2().rounded_md().bg(c(t.surface_hover)).font_family(t.font_mono).child(div().flex_1().min_w_0().child(self.write.clone())))
                    .child(self.chip("end", format!("ends with {}", ENDS[self.end].0), false).on_click(cx.listener(|s, _, _, cx| {
                        s.end = (s.end + 1) % ENDS.len();
                        cx.notify();
                    })))
                    .child(button(&t, "send", "Send", None, Kind::Quiet, cx.listener(|s, _, _, cx| s.send(cx)))));
            let legend = div().flex().flex_none().flex_wrap().items_center().gap_1().p_2().border_b_1().border_color(gpui::transparent_black())
                .children(self.record.channels.iter().enumerate().map(|(i, x)| {
                    let (name, on) = (x.name.clone(), !self.off.contains(&x.name));
                    quarter_kit::reach(&t, div().id(("channel", i))).role(Role::CheckBox).aria_label(SharedString::from(name.clone())).aria_selected(on).flex().items_center().gap_1p5().h(px(24.)).px_2().rounded_full().cursor_pointer().text_size(px(12.)).when(!on, |d| d.opacity(0.45)).hover(|h| h.bg(c(t.surface_hover))).child(div().size(px(8.)).rounded_full().bg(c(INKS[i % INKS.len()]))).child(name.clone()).child(div().font_family(t.font_mono).text_color(c(t.ink_2)).child(x.v.back().map_or(String::new(), |v| short(*v))))
                        .on_click(cx.listener(move |s, _, _, cx| {
                            if !s.off.remove(&name) { s.off.insert(name.clone()); }
                            s.draw(cx);
                            cx.notify();
                        }))
                }))
                .children((self.record.skipped > 0).then(|| div().text_size(px(12.)).text_color(c(t.ink_3)).child(format!("{} {} with a cut or damaged number {} not drawn", self.record.skipped, if self.record.skipped == 1 { "line" } else { "lines" }, if self.record.skipped == 1 { "is" } else { "are" }))))
                .children((self.record.restarts > 0).then(|| div().text_size(px(12.)).text_color(c(t.ink_3)).child(format!("The board's clock began anew {} {}: only the last run is drawn", self.record.restarts, if self.record.restarts == 1 { "time" } else { "times" }))))
                .child(div().flex_1())
                .children(SPANS.iter().enumerate().map(|(i, (_, n))| self.chip(format!("span {n}"), *n, i == self.span).on_click(cx.listener(move |s, _, _, cx| {
                    s.span = i;
                    s.draw(cx);
                    cx.notify();
                }))));
            let right = card(&t).flex().flex_col().flex_1().min_w_0().min_h_0().child(legend).child(if self.record.channels.is_empty() { div().flex().flex_1().items_center().justify_center().p_6().child(div().max_w(px(340.)).text_center().text_color(c(t.ink_3)).child("Numbers in the lines show up here as curves. Print them as temp=23.5, as rows with commas, or as the plotter of Arduino wants them.")) } else { div().flex_1().min_h_0().p_1().child(self.chart.clone()) });
            let tools = div().flex().flex_none().items_center().gap_1p5()
                .map(|d| match live.clone() {
                    Some(_) => d.child(button(&t, "close", "Disconnect", Some("x"), Kind::Quiet, cx.listener(|s, _, _, cx| s.close(cx)))).child(button(&t, "reset", "Restart the board", Some("refresh-cw"), Kind::Quiet, cx.listener(|s, _, _, _| if let Some(o) = &s.open { let _ = o.to.send(Wish::Reset); }))),
                    None => d.children(waiting.then(|| button(&t, "close", "Disconnect", Some("x"), Kind::Quiet, cx.listener(|s, _, _, cx| s.close(cx))))).child(button(&t, "again", "Pick a board", Some("cpu"), Kind::Primary, cx.listener(|s, _, _, cx| s.pick_board(cx)))),
                })
                .child(self.chip("still", if self.still { "Held" } else { "Follows" }, self.still).on_click(cx.listener(|s, _, _, cx| s.hold(cx))))
                .child(button(&t, "clear", "Clear", Some("trash"), Kind::Quiet, cx.listener(|s, _, _, cx| s.clear(cx))))
                .child(button(&t, "keep", "Save as CSV…", Some("save"), Kind::Quiet, cx.listener(|s, _, _, cx| s.keep(cx))))
                .child(button(&t, "keep-log", "Save log…", Some("file-text"), Kind::Quiet, cx.listener(|s, _, _, cx| s.keep_log(cx))))
                .child(button(&t, "copy-log", "Copy log", Some("copy"), Kind::Quiet, cx.listener(|s, _, _, cx| s.copy_log(cx))))
                .child(div().flex_1()).child(speeds);
            div().flex().flex_col().flex_1().min_h_0().gap_1p5().child(tools).child(div().flex().flex_1().min_h_0().gap_1p5().child(left).child(right))
        };
        let inside = div().size_full().flex().flex_col().child(quarter_kit::title_bar(&t, window, bar)).child(div().flex().flex_col().flex_1().min_h_0().gap_1p5().px_1p5().pb_1p5().children(said).child(body));
        quarter_kit::frame(&t, window, div().id("serial").role(Role::Application).aria_label("Serial line").track_focus(&self.focus).key_context("Serial").on_key_down(cx.listener(Self::key)).size_full().text_color(c(t.ink)).font_family(t.font_ui).text_size(px(13.)).child(inside))
    }
}

#[cfg(test)]
mod window_tests {
    use super::*;
    use quarter_shell::theme::Mode;

    fn build() -> Build {
        // A build whose ID is 1234abcd: a line that prints it passes, one that prints another fails.
        Build {
            about: "firmware.elf".into(),
            proven: true,
            name: Box::new(|_| vec![]),
            fault: Box::new(|_| None),
            check: Box::new(|lines| lines.iter().rev().find_map(|l| l.strip_prefix("Build ID: ")).map(|id| Check { level: if id == "1234abcd" { Level::Pass } else { Level::Fail }, text: format!("printed {id}") })),
            unprinted: Check { level: Level::NotChecked, text: "no ID printed".into() },
            analyze: Rc::new(|_, _| {}),
        }
    }

    struct Row(Check);

    impl Render for Row {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            check_row(&Theme::new(Mode::Light, None), &self.0)
        }
    }

    /// The serial window itself, as the app opens it, with nothing on a port.
    fn window(cx: &mut gpui::TestAppContext) -> (Entity<Line>, &mut gpui::VisualTestContext) {
        // A port is opened on a thread of its own, whose answer the scheduler of the tests has to be told of.
        cx.executor().allow_parking();
        cx.update(|cx| quarter_kit::settings::init("Kernel", &[], cx));
        cx.add_window_view(|w, cx| Line::new("kernel", w, cx))
    }

    /// The window without a mouse: Space holds the log, Ctrl+C copies it and Ctrl+K clears it, and Tab reaches the
    /// controls, from where Escape leads back.
    #[gpui::test]
    fn the_serial_window_answers_the_keyboard(cx: &mut gpui::TestAppContext) {
        let (line, cx) = window(cx);
        line.update(cx, |s, cx| {
            feed(s, "boot\ntemp=23.5\n");
            cx.notify();
        });
        cx.run_until_parked();
        let main = if cfg!(target_os = "macos") { "cmd" } else { "ctrl" };
        let press = |cx: &mut gpui::VisualTestContext, keys: &str| {
            cx.simulate_keystrokes(keys);
            cx.run_until_parked();
        };
        let home = |cx: &mut gpui::VisualTestContext| cx.update(|w, cx| line.read(cx).focus.is_focused(w));
        press(cx, "space");
        assert!(line.read_with(cx, |s, _| s.still), "Space holds the log");
        press(cx, "tab");
        assert!(!home(cx), "Tab reaches a control");
        press(cx, "escape");
        assert!(home(cx), "Escape leads back");
        press(cx, &format!("{main}-c"));
        assert!(cx.update(|_, cx| cx.read_from_clipboard().and_then(|i| i.text())).is_some_and(|t| t.contains("temp=23.5")));
        press(cx, &format!("{main}-k"));
        assert_eq!(line.read_with(cx, |s, _| s.rows()), 0, "cleared");
    }

    /// The build above, which also names each line after its own words and knows a fault by "PC:".
    fn naming_build() -> Build {
        Build {
            name: Box::new(|l| vec![Named { at: 0..0, text: format!("name of {l}"), unproven: false }]),
            fault: Box::new(|lines| lines.iter().find(|l| l.starts_with("PC:")).cloned()),
            ..build()
        }
    }

    /// A port that counts as open, without a board behind it. The answer says when the window let go of it.
    fn open_port(s: &mut Line) -> Arc<AtomicBool> {
        let (to, _) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        s.open = Some(Port { stop: stop.clone(), to, began: Instant::now(), name: "no-such-port".into(), board: None, again: false });
        stop
    }

    fn feed(s: &mut Line, text: &str) {
        s.record.take(0.0, text.as_bytes());
        s.find_fault();
    }

    fn level(s: &Line) -> Option<Level> {
        s.seen.checked.as_ref().map(|k| k.level)
    }

    fn texts(s: &Line) -> Vec<String> {
        s.record.lines.iter().map(|l| l.text.clone()).collect()
    }

    /// Clear replaces the lines. The build check, the names of the lines and the fault were worked out from the old ones.
    #[gpui::test]
    fn nothing_worked_out_from_the_old_lines_stays_after_clear(cx: &mut gpui::TestAppContext) {
        let (line, cx) = window(cx);
        line.update(cx, |s, cx| {
            s.given(Some(naming_build()));
            feed(s, "boot\nBuild ID: 1234abcd\nPC: 0x1\n");
            assert_eq!(s.names_of(2).unwrap()[0].text, "name of PC: 0x1");
            assert_eq!((level(s), s.fault.as_deref()), (Some(Level::Pass), Some("PC: 0x1")));
            s.clear(cx);
            assert_eq!((level(s), s.fault.as_deref()), (None, None), "no line says anything now");
            feed(s, "Build ID: 99999999\nsecond\nthird\n");
            assert_eq!(level(s), Some(Level::Fail), "the first lines after Clear are read");
            assert_eq!(s.names_of(2).unwrap()[0].text, "name of third");
        });
    }

    /// The speed that is already picked changes nothing. Another one opens the port again, and the log stays.
    #[gpui::test]
    fn a_speed_chip_keeps_the_log(cx: &mut gpui::TestAppContext) {
        let (line, cx) = window(cx);
        line.update(cx, |s, cx| {
            let stop = open_port(s);
            feed(s, "temp=1\ntemp=2\n");
            s.set_speed(115_200, cx);
            assert!(!stop.load(Ordering::Relaxed), "the same speed opens nothing again");
            assert_eq!(texts(s), ["temp=1", "temp=2"]);
            s.set_speed(9600, cx);
            assert!(stop.load(Ordering::Relaxed), "the port at the old speed is let go");
            assert_eq!((s.speed, s.open.is_some()), (9600, true));
            assert_eq!(texts(s), ["temp=1", "temp=2"]);
            assert_eq!(s.record.channels[0].v, [1., 2.]);
            s.open = None;
        });
    }

    /// The board fell off the bus. Picking one again keeps what it had said, and the build check starts from there: the
    /// ID that was printed before says nothing of the board that is picked now.
    #[gpui::test]
    fn picking_a_board_again_keeps_the_log_and_checks_the_build_anew(cx: &mut gpui::TestAppContext) {
        let (line, cx) = window(cx);
        line.update(cx, |s, cx| {
            s.given(Some(naming_build()));
            feed(s, "Build ID: 1234abcd\nGuru Meditation\n");
            assert_eq!(level(s), Some(Level::Pass));
            s.pick_board(cx);
            assert_eq!(texts(s), ["Build ID: 1234abcd", "Guru Meditation"], "asking for the list takes nothing away");
            s.pick("no-such-port".into(), cx);
            assert_eq!(texts(s), ["Build ID: 1234abcd", "Guru Meditation"]);
            assert_eq!(level(s), None);
            // Kernel gives the build again when it has read the ELF: the old ID is still not read.
            s.given(Some(naming_build()));
            assert_eq!(level(s), None);
            feed(s, "boot\nBuild ID: 99999999\n");
            assert_eq!(level(s), Some(Level::Fail));
            s.open = None;
        });
    }

    /// A prompt has no newline. It is drawn as the last row, and stays as a line when the port is closed.
    #[gpui::test]
    fn a_prompt_without_a_newline_is_shown_and_kept(cx: &mut gpui::TestAppContext) {
        let (line, cx) = window(cx);
        line.update(cx, |s, cx| {
            open_port(s);
            feed(s, "Enter WiFi password: ");
            cx.notify();
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds("open-line").is_some(), "the window draws what stands without an end");
        line.update(cx, |s, cx| {
            s.close(cx);
            assert_eq!(texts(s), ["Enter WiFi password: "]);
            assert_eq!(s.record.open(), "");
        });
    }

    /// The serial window's reading of a board's lines: Not checked until an ID is printed, then PASS or FAIL for the last
    /// one, reading only new lines, and starting again when it is given another build. Then each answer is drawn as a row.
    #[gpui::test]
    fn the_serial_window_says_whether_the_board_runs_the_build(cx: &mut gpui::TestAppContext) {
        let (b, mut record, mut seen) = (build(), Record::default(), Seen::default());
        let mut feed = |text: &str| {
            record.take(0.0, text.as_bytes());
            seen.look(&b, &record);
            seen.checked.as_ref().map(|k| k.level)
        };
        assert_eq!(feed("boot\ntemp=23.5\n"), None, "nothing printed yet: the row says what the build gives for that");
        assert_eq!(feed("Build ID: 99999999\n"), Some(Level::Fail));
        assert_eq!(feed("temp=24\nBuild ID: 1234abcd\n"), Some(Level::Pass), "the last ID printed counts");
        assert_eq!(feed("temp=25\n"), Some(Level::Pass), "lines without an ID leave it");
        for level in [Level::Pass, Level::Fail, Level::NotChecked] {
            let (_, cx) = cx.add_window_view(|_, _| Row(Check { level, text: "x".into() }));
            cx.run_until_parked();
        }
    }

    fn usb(serial: Option<&str>) -> Option<Usb> {
        Some(Usb { vid: 0x303a, pid: 0x1001, serial: serial.map(String::from) })
    }

    fn there(all: &[(&str, Option<Usb>)]) -> Vec<(String, Option<Usb>)> {
        all.iter().map(|p| (p.0.to_string(), p.1.clone())).collect()
    }

    #[test]
    fn a_board_is_found_again_and_another_device_is_not_taken_for_it() {
        let other = Some(Usb { vid: 0x1a86, pid: 0x7523, serial: None });
        let b = Board::at("a", &there(&[("a", usb(Some("1")))])).unwrap();
        assert_eq!(b.find(&there(&[("a", usb(Some("1")))])).as_deref(), Some("a"));
        assert_eq!(b.find(&there(&[("a", other.clone())])), None, "another device took the name");
        assert_eq!(b.find(&there(&[("a", usb(Some("2")))])), None, "another board of the same kind");
        assert_eq!(b.find(&there(&[("b", usb(Some("1")))])).as_deref(), Some("b"), "the serial number says it is this one");
        let plain = Board::at("a", &there(&[("a", usb(None))])).unwrap();
        assert_eq!(plain.find(&there(&[("b", usb(None))])), None, "without a serial number only the old name");
        let two = there(&[("a", usb(Some("1"))), ("b", usb(Some("1")))]);
        let first = Board::at("a", &two).unwrap();
        assert_eq!(first.find(&two[1..]), None, "the other port of the same device");
    }

    /// After an upload a board can be another product, or have another name. The serial number says that it is the same one.
    #[test]
    fn a_board_with_new_firmware_is_found_under_its_port_or_its_serial_number() {
        let new = |serial: &str| Some(Usb { vid: 0x303a, pid: 0x4001, serial: Some(serial.into()) });
        let known = Board::at("a", &there(&[("a", usb(Some("1")))]));
        let b = Board::uploaded("a".into(), known);
        assert_eq!(b.find(&there(&[("a", new("1"))])).as_deref(), Some("a"));
        assert_eq!(b.find(&there(&[("b", new("1"))])).as_deref(), Some("b"));
        assert_eq!(b.find(&there(&[("b", new("2"))])), None, "another board");
        assert_eq!(Board::uploaded("a".into(), None).find(&there(&[("b", new("1"))])), None, "nothing is known but the name");
        // No board was there: the first one that comes, and not one that was built into the computer.
        assert_eq!(Board::any().find(&there(&[("ttyS0", None)])), None);
        assert_eq!(Board::any().find(&there(&[("ttyS0", None), ("a", new("1"))])).as_deref(), Some("a"));
        assert_eq!(Board::any().find(&there(&[("a", new("1")), ("b", new("2"))])), None, "which one is not known");
    }

    /// The port is not there right after the upload. That is waited for, and what it is is learnt when it opens.
    #[gpui::test]
    fn the_board_of_an_upload_is_waited_for(cx: &mut gpui::TestAppContext) {
        let (line, cx) = window(cx);
        line.update(cx, |s, cx| {
            s.follow(Some("no-such-port".into()), 9600, Some("new firmware".into()), cx);
            assert_eq!(s.told().as_deref(), Some("Waiting for no-such-port after the upload"));
            s.lost("no-such-port is not there, or another program holds it".into(), cx);
            assert_eq!(s.told().as_deref(), Some("no-such-port is not there, or another program holds it. It is tried again until it opens"));
            s.come_back(s.waits, &there(&[("no-such-port", usb(Some("1")))]), cx);
            assert!(s.open.as_ref().is_some_and(|o| o.again));
            s.opened(Board::at("no-such-port", &there(&[("no-such-port", usb(Some("1")))])));
            assert!(s.told().is_none() && s.awaited().is_none());
            assert!(s.open.as_ref().and_then(|o| o.board.as_ref()).is_some_and(|b| !b.loose && b.usb == usb(Some("1"))));
            assert_eq!((s.speed, texts(s)), (9600, vec!["new firmware".to_string()]));
            // It had opened as the bootloader, and comes back as the product of the new program.
            let app = Some(Usb { vid: 0x303a, pid: 0x4001, serial: Some("1".into()) });
            s.lost("no-such-port is gone".into(), cx);
            s.come_back(s.waits, &there(&[("no-such-port", app.clone())]), cx);
            assert!(s.open.as_ref().is_some_and(|o| o.again), "soon after the upload another product is taken");
            s.opened(Board::at("no-such-port", &there(&[("no-such-port", app)])));
            s.fresh = Instant::now().checked_sub(RESTARTS);
            s.lost("no-such-port is gone".into(), cx);
            s.come_back(s.waits, &there(&[("no-such-port", usb(Some("1")))]), cx);
            assert!(s.open.is_none(), "later it is another board");
            s.open = None;
        });
    }

    /// A line that takes so many bytes and then no more, as a firmware does that never reads.
    struct Narrow(usize, Vec<u8>);

    impl Write for Narrow {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            let n = b.len().min(self.0 - self.1.len());
            if n == 0 {
                return Err(std::io::ErrorKind::TimedOut.into());
            }
            self.1.extend(&b[..n]);
            Ok(n)
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_board_that_does_not_read_keeps_the_rest_waiting_and_is_no_error() {
        let mut out: Vec<u8> = (0..200).collect();
        let mut p = Narrow(150, vec![]);
        assert!(write_some(&mut p, &mut out).unwrap());
        assert_eq!((p.1.len(), out.len(), out[0]), (150, 50, 150));
        assert!(!write_some(&mut p, &mut out).unwrap(), "nothing more goes out");
        p.0 = 1000;
        assert!(write_some(&mut p, &mut out).unwrap() && out.is_empty());
        assert_eq!(p.1, (0..200).collect::<Vec<u8>>());
    }

    /// A board that falls off is waited for, with the log and the speed kept, and comes back by itself.
    #[gpui::test]
    fn a_lost_board_is_waited_for_and_opened_again(cx: &mut gpui::TestAppContext) {
        let (line, cx) = window(cx);
        line.update(cx, |s, cx| {
            s.speed = 9600;
            open_port(s);
            s.opened(Board::at("no-such-port", &there(&[("no-such-port", usb(Some("1")))])));
            feed(s, "boot\n");
            s.lost("no-such-port is gone".into(), cx);
            assert_eq!(s.told().as_deref(), Some("no-such-port is gone. Waiting for it to come back"));
            s.come_back(s.waits, &there(&[("no-such-port", usb(Some("2")))]), cx);
            assert!(s.open.is_none(), "another board is left alone");
            s.come_back(s.waits, &there(&[("no-such-port", usb(Some("1")))]), cx);
            assert!(s.open.as_ref().is_some_and(|o| o.again));
            s.opened(None);
            assert_eq!(s.told().as_deref(), Some("Connected to no-such-port again"));
            assert_eq!((s.speed, texts(s)), (9600, vec!["boot".to_string()]));
            assert!(s.awaited().is_none());
            s.open = None;
        });
    }

    /// Disconnect, another board and an upload each end the wait.
    #[gpui::test]
    fn the_wait_ends_when_it_is_called_off(cx: &mut gpui::TestAppContext) {
        let (line, cx) = window(cx);
        line.update(cx, |s, cx| {
            let lose = |s: &mut Line, cx: &mut Context<Line>| {
                open_port(s);
                s.opened(Board::at("no-such-port", &there(&[("no-such-port", None)])));
                s.lost("no-such-port is gone".into(), cx);
                assert!(s.awaited().is_some());
            };
            lose(s, cx);
            s.close(cx);
            assert!(s.awaited().is_none() && s.told().is_none());
            lose(s, cx);
            s.pick("another-port".into(), cx);
            assert!(s.awaited().is_none());
            lose(s, cx);
            assert_eq!(s.hand_over(&[], cx), None, "a board that is not there is not given to the upload");
            assert!(s.awaited().is_none() && s.open.is_none(), "and its port is not taken from it");
            lose(s, cx);
            assert_eq!(s.hand_over(&there(&[("no-such-port", None)]), cx), Some(("no-such-port".into(), 115_200)));
            assert!(s.awaited().is_none() && s.open.is_none());
        });
    }
}
