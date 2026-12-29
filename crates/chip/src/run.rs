//! Running a test with the simulator that is on this computer.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use crate::{Design, Language, Note, Test, notes, place, telling, verdict};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Passed,
    Failed,
    /// It ran to its end and said nothing about whether that was right.
    Silent,
    /// It could not be built.
    Broken,
    /// It went on and on.
    Endless,
    /// Its waves grew until there was no room for them.
    Full,
    Stopped,
    /// The simulator for it is not here.
    Missing,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Outcome {
    pub verdict: Verdict,
    pub notes: Vec<Note>,
    /// What it wrote, or the end of it when that was much.
    pub said: String,
    pub dump: Option<PathBuf>,
    pub seconds: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Tool {
    pub path: PathBuf,
    pub version: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Tools {
    pub iverilog: Option<Tool>,
    pub ghdl: Option<Tool>,
    pub yosys: Option<Tool>,
}

/// Where simulators are, beside the places that the system looks in.
fn places() -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default();
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from).unwrap_or_default();
    v.extend(["/opt/homebrew/bin", "/usr/local/bin", "C:\\iverilog\\bin", "C:\\Program Files\\iverilog\\bin", "/opt/oss-cad-suite/bin", "C:\\oss-cad-suite\\bin"].map(PathBuf::from));
    v.extend([home.join("oss-cad-suite").join("bin"), home.join("scoop").join("shims")]);
    v
}

impl Tools {
    pub fn find() -> Tools {
        let dirs = places();
        let one = |name: &str, ask: &str| {
            let file = if cfg!(windows) { format!("{name}.exe") } else { name.into() };
            let path = dirs.iter().map(|d| d.join(&file)).find(|p| p.is_file())?;
            let said = Job::new(&path, Path::new("."), Duration::from_secs(5)).run(&[ask.into()], &AtomicBool::new(false), || false).said;
            Some(Tool { path, version: said.lines().next().unwrap_or("").trim().to_string() })
        };
        Tools { iverilog: one("iverilog", "-V"), ghdl: one("ghdl", "--version"), yosys: one("yosys", "-V") }
    }

    /// How to get Yosys: a line to type on Linux, a page to go to elsewhere. Voltage never downloads it.
    pub fn get_yosys() -> &'static str {
        match std::env::consts::OS {
            "linux" => "sudo apt install --no-install-recommends yosys",
            _ => "Get the OSS CAD Suite of YosysHQ from github.com/YosysHQ/oss-cad-suite-build and unpack it, then start Voltage again. Voltage never downloads it.",
        }
    }

    /// The line that gets the simulator for a language on this system.
    pub fn get(l: Language) -> &'static str {
        match (l, std::env::consts::OS) {
            (Language::Verilog, "windows") => "winget install --id Icarus.Verilog -e",
            (Language::Verilog, "macos") => "brew install icarus-verilog",
            (Language::Verilog, _) => "sudo apt install iverilog",
            (Language::Vhdl, "windows") => "winget install --id ghdl.ghdl.ucrt64.mcode -e",
            (Language::Vhdl, "macos") => "brew install --cask ghdl",
            (Language::Vhdl, _) => "sudo apt install ghdl",
        }
    }
}

/// A program that is watched: it ends by itself, by its limit, or when it is told to.
pub struct Job<'a> {
    program: &'a Path,
    dir: &'a Path,
    limit: Duration,
}

pub struct Done {
    pub good: bool,
    pub said: String,
    /// The lines that count for the verdict, all of them, also those that `said` had to leave out.
    pub telling: String,
    pub late: bool,
    /// `over` ended it.
    pub over: bool,
    pub stopped: bool,
}

/// What is kept of what a program says: the beginning and the end, since both matter.
const KEPT: usize = 400_000;
/// Lines that count for the verdict are kept beside that, up to here.
const TELLING: usize = 4000;
/// Stands where something was left out.
pub const LEFT_OUT: &str = "(a part of what it wrote was left out here)";

/// What both pipes of a program wrote, in the order in which it came.
#[derive(Default)]
struct Heard {
    said: Vec<u8>,
    telling: Vec<String>,
}

impl Heard {
    fn line(&mut self, l: &[u8]) {
        let text = String::from_utf8_lossy(l);
        if self.telling.len() < TELLING && telling(text.trim_end()) {
            self.telling.push(text.trim_end().to_string());
        }
        self.said.extend_from_slice(l);
        if self.said.len() > KEPT * 2 {
            // Whole lines go, so that none becomes another one.
            let from = self.said[..KEPT / 2].iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1);
            let to = KEPT * 3 / 2 + self.said[KEPT * 3 / 2..].iter().position(|b| *b == b'\n').map_or(0, |i| i + 1);
            // The mark of an earlier cut lies in this piece, so there is always one.
            self.said.splice(from..to, format!("{LEFT_OUT}\n").into_bytes());
        }
    }
}

impl<'a> Job<'a> {
    pub fn new(program: &'a Path, dir: &'a Path, limit: Duration) -> Job<'a> {
        Job { program, dir, limit }
    }

    /// `over` may end it too, for what only the caller sees.
    pub fn run(&self, args: &[String], stop: &AtomicBool, over: impl Fn() -> bool) -> Done {
        let mut c = Command::new(self.program);
        c.args(args).current_dir(self.dir).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        // Simulators of a packed set look for their parts beside themselves.
        if let Some(d) = self.program.parent() {
            let path = std::env::var_os("PATH").unwrap_or_default();
            if let Ok(p) = std::env::join_paths(std::iter::once(d.to_path_buf()).chain(std::env::split_paths(&path))) {
                c.env("PATH", p);
            }
        }
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut c, 0x0800_0000);
        // A group of its own, so that what it starts ends with it: iverilog runs its parts as programs of their own.
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut c, 0);
        let mut child = match c.spawn() {
            Ok(c) => c,
            Err(e) => return Done { good: false, said: format!("{} did not start: {e}", self.program.display()), telling: String::new(), late: false, over: false, stopped: false },
        };
        let heard = Arc::new(Mutex::new(Heard::default()));
        let pipes: Vec<Box<dyn Read + Send>> = child.stdout.take().map(|p| Box::new(p) as Box<dyn Read + Send>).into_iter().chain(child.stderr.take().map(|p| Box::new(p) as Box<dyn Read + Send>)).collect();
        let readers: Vec<_> = pipes.into_iter().map(|mut p| {
            let heard = heard.clone();
            std::thread::spawn(move || {
                let (mut b, mut rest) = ([0u8; 8192], Vec::<u8>::new());
                while let Ok(n) = p.read(&mut b) {
                    if n == 0 {
                        break;
                    }
                    rest.extend_from_slice(&b[..n]);
                    // Whole lines only, and one without an end is cut when it is longer than any line is.
                    let end = match rest.iter().rposition(|b| *b == b'\n') { Some(i) => i + 1, None if rest.len() > 65_536 => rest.len(), None => continue };
                    if let Ok(mut h) = heard.lock() {
                        rest[..end].split_inclusive(|b| *b == b'\n').for_each(|l| h.line(l));
                    }
                    rest.drain(..end);
                }
                if let (false, Ok(mut h)) = (rest.is_empty(), heard.lock()) {
                    h.line(&rest);
                }
            })
        }).collect();
        let began = Instant::now();
        let (mut late, mut full, mut stopped, mut good) = (false, false, false, false);
        let mut wait = 1;
        loop {
            match child.try_wait() {
                Ok(Some(s)) => {
                    good = s.success();
                    break;
                }
                Err(_) => break,
                Ok(None) => {}
            }
            (late, full, stopped) = (began.elapsed() > self.limit, over(), stop.load(Ordering::Relaxed));
            if late || full || stopped {
                // The whole group: else a part of it holds the pipes, and the wait for them has no end.
                #[cfg(unix)]
                let _ = Command::new("kill").args(["-KILL", "--", &format!("-{}", child.id())]).stderr(Stdio::null()).status();
                #[cfg(windows)]
                let _ = Command::new("taskkill").args(["/T", "/F", "/PID", &child.id().to_string()]).stdout(Stdio::null()).stderr(Stdio::null()).status();
                let _ = child.kill();
                let _ = child.wait();
                break;
            }
            // Short tests are over at once, and a long one is not asked all the time.
            std::thread::sleep(Duration::from_millis(wait));
            wait = (wait * 2).min(50);
        }
        readers.into_iter().for_each(|r| _ = r.join());
        let (said, telling) = heard.lock().map(|h| (String::from_utf8_lossy(&h.said).into_owned(), h.telling.join("\n"))).unwrap_or_default();
        Done { good, said, telling, late, over: full, stopped }
    }
}

/// The largest file of waves that a run may write.
const MOST: u64 = 2 << 30;

/// Builds a test and runs it. What it makes goes to `out`, which belongs to this test alone.
pub fn run(d: &Design, t: &Test, root: &Path, tools: &Tools, out: &Path, limit: Duration, stop: &AtomicBool) -> Outcome {
    let clock = Instant::now();
    // Where the waves go is our business, and that a test ended is no news.
    let clean = |said: String| said.lines().filter(|l| !l.starts_with("VCD info:") && !l.contains("$finish called at")).map(|l| format!("{l}\n")).collect::<String>();
    let end = |verdict, said: String, dump| { let said = clean(said); Outcome { verdict, notes: notes(&said), said, dump, seconds: clock.elapsed().as_secs_f64() } };
    if let Err(e) = fs::create_dir_all(out) {
        return end(Verdict::Broken, format!("{} cannot be written: {e}", out.display()), None);
    }
    let dir = place(t, root);
    let say = |p: &Path| p.to_string_lossy().into_owned();
    let own = out.join("waves.vcd");
    let _ = fs::remove_file(&own);
    let dump = match &t.dump { Some(x) => dir.join(x), None => own.clone() };
    // A file that stands there from an older run says nothing about this one.
    let began = SystemTime::now() - Duration::from_secs(2);
    let fresh = |p: &Path| fs::metadata(p).ok().filter(|m| m.is_file() && m.modified().is_ok_and(|t| t >= began));
    let full = || fresh(&dump).is_some_and(|m| m.len() > MOST);
    let (built, ran) = match t.language {
        Language::Verilog => {
            let Some(tool) = &tools.iverilog else { return end(Verdict::Missing, String::new(), None) };
            let made = out.join("test.vvp");
            let mut args: Vec<String> = ["-g2012", "-Wall", "-Wno-timescale", "-o"].map(String::from).to_vec();
            args.push(say(&made));
            args.extend(["-s".into(), t.name.clone()]);
            for i in d.includes.iter().map(PathBuf::as_path).chain(t.files.iter().filter_map(|f| f.parent())) {
                args.push(format!("-I{}", i.display()));
            }
            // A test that writes no waves by itself gets a second top that does it, so nobody has to add lines.
            if t.dump.is_none() {
                let extra = out.join("quarter_waves.v");
                let text = format!("module quarter_waves;\n  initial begin\n    $dumpfile(\"{}\");\n    $dumpvars(0, {});\n  end\nendmodule\n", say(&own).replace('\\', "/"), t.name);
                if fs::write(&extra, text).is_ok() {
                    args.extend(["-s".into(), "quarter_waves".into(), say(&extra)]);
                }
            }
            args.extend(t.files.iter().map(|f| say(f)));
            let built = Job::new(&tool.path, &dir, Duration::from_secs(120)).run(&args, stop, || false);
            if !built.good {
                (built, None)
            } else {
                let vvp = tool.path.with_file_name(if cfg!(windows) { "vvp.exe" } else { "vvp" });
                // -N: a $stop ends it, and says so with its code.
                let ran = Job::new(&vvp, &dir, limit).run(&["-N".into(), say(&made)], stop, full);
                (built, Some(ran))
            }
        }
        Language::Vhdl => {
            let Some(tool) = &tools.ghdl else { return end(Verdict::Missing, String::new(), None) };
            let base = ["--std=08".to_string(), format!("--workdir={}", out.display())];
            let with = |first: &[&str], rest: Vec<String>| first.iter().map(|s| s.to_string()).chain(base.clone()).chain(rest).collect::<Vec<String>>();
            let job = |l| Job::new(&tool.path, &dir, l);
            let mut built = job(Duration::from_secs(120)).run(&with(&["-i"], t.files.iter().map(|f| say(f)).collect()), stop, || false);
            if built.good {
                let exe = out.join("test.exe");
                let more = job(Duration::from_secs(120)).run(&with(&["-m"], vec!["-o".into(), say(&exe), t.name.clone()]), stop, || false);
                built = Done { said: built.said + &more.said, ..more };
            }
            if !built.good {
                (built, None)
            } else {
                // Some kinds of GHDL make a program, and the others run the design themselves.
                let exe = out.join("test.exe");
                let last = vec![format!("--vcd={}", say(&own)), "--assert-level=error".into()];
                let ran = if exe.is_file() { Job::new(&exe, &dir, limit).run(&last, stop, full) } else { job(limit).run(&with(&["-r"], [vec![t.name.clone()], last].concat()), stop, full) };
                (built, Some(ran))
            }
        }
    };
    let Some(ran) = ran else { return end(if built.stopped { Verdict::Stopped } else { Verdict::Broken }, built.said, None) };
    let waves = [&dump, &own].into_iter().find(|p| fresh(p).is_some()).cloned();
    let verdict = if ran.stopped { Verdict::Stopped } else if ran.over { Verdict::Full } else if ran.late { Verdict::Endless } else { verdict(&ran.telling, ran.good) };
    // Warnings of the build stay with the outcome: they are often the reason.
    let mut o = end(verdict, ran.said, waves);
    o.notes = notes(&ran.telling);
    o.notes.extend(notes(&built.said));
    o
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn a_program_is_ended_when_it_goes_on() {
        let sh = Path::new("/bin/sh");
        let job = |s: &str, l: f64, stop: bool| Job::new(sh, Path::new("/"), Duration::from_secs_f64(l)).run(&["-c".into(), s.into()], &AtomicBool::new(stop), || false);
        let d = job("echo one; echo two >&2", 5., false);
        assert!(d.good && d.said.contains("one") && d.said.contains("two") && !d.late);
        assert!(!job("exit 3", 5., false).good);
        let t = Instant::now();
        assert!(job("exec sleep 30", 0.2, false).late);
        assert!(job("exec sleep 30", 9., true).stopped);
        assert!(t.elapsed() < Duration::from_secs(3));
        // What it started ends with it, and nobody waits for the pipes.
        let t = Instant::now();
        assert!(job("sleep 30 & sleep 30; echo no", 0.2, false).late);
        assert!(t.elapsed() < Duration::from_secs(3));
        let d = job("i=0; while [ $i -lt 60000 ]; do echo line number $i of many; i=$((i+1)); done", 20., false);
        assert!(d.said.len() <= KEPT * 2 && d.said.starts_with("line number 0") && d.said.trim_end().ends_with("59999 of many"));
        assert_eq!(d.said.matches(LEFT_OUT).count(), 1);
        // A line that went wrong in the middle of much is not lost with it.
        let d = job("i=0; while [ $i -lt 60000 ]; do echo line number $i of many; if [ $i = 30000 ]; then echo 'ERROR: x.v:9: broken'; fi; i=$((i+1)); done; echo all tests passed", 20., false);
        assert!(!d.said.contains("broken") && d.telling == "ERROR: x.v:9: broken\nall tests passed", "{}", d.telling);
        assert_eq!(verdict(&d.telling, true), Verdict::Failed);
    }

    #[test]
    fn the_first_design_passes_its_own_tests() {
        let tools = Tools::find();
        let dir = std::env::temp_dir().join(format!("quarter-chip-start-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        crate::start(&dir).unwrap();
        assert!(crate::start(&dir).is_err(), "it never writes over something");
        let d = Design::folder(&dir);
        assert_eq!(d.tests.len(), 2);
        if tools.iverilog.is_some() {
            for t in &d.tests {
                let o = run(&d, t, &dir, &tools, &dir.join(".out").join(&t.name), Duration::from_secs(20), &AtomicBool::new(false));
                assert_eq!((o.verdict, o.notes.len()), (Verdict::Passed, 0), "{o:?}");
            }
            // The mistake that the first page asks for is found, and at its line.
            let f = dir.join("rtl/uart_tx.v");
            fs::write(&f, fs::read_to_string(&f).unwrap().replace("{1'b1, data, 1'b0}", "{1'b1, ~data, 1'b0}")).unwrap();
            let o = run(&d, &d.tests[1], &dir, &tools, &dir.join(".out/x"), Duration::from_secs(20), &AtomicBool::new(false));
            assert_eq!((o.verdict, o.notes[0].text.as_str()), (Verdict::Failed, "sent 55, read aa"), "{o:?}");
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    /// With a real Icarus, when one is here.
    #[test]
    fn tests_run() {
        let tools = Tools::find();
        if tools.iverilog.is_none() {
            return println!("SKIPPED: no iverilog here");
        }
        let dir = std::env::temp_dir().join(format!("quarter-chip-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("rtl")).unwrap();
        fs::write(dir.join("rtl/counter.v"), "module counter(input clk, input rst, output reg [3:0] q);\n  always @(posedge clk) if (rst) q <= 0; else q <= q + 1;\nendmodule\n").unwrap();
        let tb = |name: &str, want: u32, tail: &str| format!("`timescale 1ns/1ps\nmodule {name};\n  reg clk = 0, rst = 1; wire [3:0] q;\n  counter dut(clk, rst, q);\n  always #5 clk = ~clk;\n  initial begin\n    #12 rst = 0; #50;\n    if (q !== {want}) $error(\"q is %0d\", q); else $display(\"PASS\");\n    {tail}\n  end\nendmodule\n");
        fs::write(dir.join("good_tb.v"), tb("good_tb", 5, "$finish;")).unwrap();
        fs::write(dir.join("bad_tb.v"), tb("bad_tb", 6, "$finish;")).unwrap();
        fs::write(dir.join("long_tb.v"), tb("long_tb", 5, "")).unwrap();
        fs::write(dir.join("broken_tb.v"), tb("broken_tb", 5, "$finish").replace("rst = 1;", "rst = 1")).unwrap();
        let d = Design::folder(&dir);
        assert_eq!(d.tests.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["bad_tb", "broken_tb", "good_tb", "long_tb"]);
        let go = |n: &str| run(&d, d.tests.iter().find(|t| t.name == n).unwrap(), &dir, &tools, &dir.join(".out").join(n), Duration::from_secs(2), &AtomicBool::new(false));
        let g = go("good_tb");
        assert_eq!(g.verdict, Verdict::Passed, "{g:?}");
        assert!(fs::read_to_string(g.dump.unwrap()).unwrap().contains("$scope module dut"));
        let b = go("bad_tb");
        assert_eq!((b.verdict, b.notes[0].line, b.notes[0].text.as_str()), (Verdict::Failed, 8, "q is 5"), "{b:?}");
        assert_eq!(go("long_tb").verdict, Verdict::Endless);
        let b = go("broken_tb");
        assert!(b.verdict == Verdict::Broken && b.notes[0].help.is_some(), "{b:?}");
        fs::remove_dir_all(&dir).unwrap();
    }
}
