//! `voltage converter FOLDER`: the one report of a DC-DC converter that was measured on a bench. The folder holds
//! `converter.txt` (what it has to do, and which file holds what, see [`spec`]) and the files that the instruments saved:
//! the table of loads, a sweep of the loop gain, and scope captures of the start, the ripple and the switch node.
//!
//! Each line of the specification gets one answer: PASS, FAIL by how much, or Not checked and why. A load that was not
//! measured, a phase that nobody explained and a ringing that the scope sampled too slowly are Not checked.

pub mod gain;
pub mod out;
pub mod simulation;
pub mod spec;
pub mod table;
pub mod waves;

use std::path::Path;

use quarter_report::limits::Answer;
use quarter_report::text;

use spec::{File, Kind, Spec, Want, SPEC};

/// The largest file that is read: smaller than for the other commands, for it is read whole and split into cells.
const MOST_BYTES: u64 = 1 << 30;

/// The answer to one line.
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub value: Option<f64>,
    /// "89.1 %, measured with 12.0 V in".
    pub found: String,
    pub answer: Answer,
    /// How far the value may be off, as it was held.
    pub doubt: f64,
}

impl Found {
    fn no(why: String) -> Found {
        Found { value: None, found: String::new(), answer: Answer::NotChecked(why), doubt: 0. }
    }

    /// Holds a value against the limits of a line. Nearer to one of them than `doubt`, it is Not checked, and the reason says
    /// which way it reads.
    fn hold(w: &Want, value: f64, doubt: f64, tail: &str, why: &str) -> Found {
        let limits: Vec<f64> = w.least.into_iter().chain(w.most).collect();
        // A value worked out to lie exactly on its limit (33 mV of 3.3 V is 1 %) can come out of the arithmetic a few last
        // digits beside it: 1.0000000000000109 %. Within a part in 10^12 of the numbers held against each other it is the limit
        // itself. That is some thousand times the rounding of a sum, and far under the last digit of any meter, scope or file,
        // so a real miss is never taken for one: a limit of 75.000000001 % still fails a value of 75 %.
        let value = limits.iter().copied().find(|l| (value - l).abs() <= 1e-12 * value.abs().max(l.abs())).unwrap_or(value);
        let near = limits.iter().map(|l| (value - l).abs()).fold(f64::INFINITY, f64::min);
        let reads = if w.least.is_none_or(|l| value >= l) && w.most.is_none_or(|m| value <= m) { "pass" } else { "fail" };
        let because = format!("It reads as a {reads} by {}, inside the uncertainty of ±{} ({why}).", small(near, w.unit), small(doubt, w.unit));
        let answer = quarter_report::limits::hold(value, doubt, w.least, w.most, &because);
        let shown = if w.unit == "%" && value.abs() < 10. { small(value, "%") } else { quarter_report::beside(value, &limits, w.unit) };
        Found { value: value.is_finite().then_some(value), found: if tail.is_empty() { shown } else { format!("{shown}, {tail}") }, answer, doubt }
    }

    fn passed(&self) -> bool {
        self.answer == Answer::Held
    }

    /// For what was seen only in part: it can fail, and it cannot pass.
    fn only_seen(mut self, why: Option<String>) -> Found {
        if let (true, Some(why)) = (self.passed(), why) {
            self.answer = Answer::NotChecked(why);
        }
        self
    }

    /// Neither a pass nor a fail, whatever the number is.
    fn open(mut self, why: String) -> Found {
        self.answer = Answer::NotChecked(why);
        self
    }

    /// The worse, the lower.
    fn rank(&self) -> u8 {
        match self.answer { Answer::Crossed => 0, Answer::NotChecked(_) => 1, Answer::Held => 2 }
    }
}

/// A small percent with two places: a regulation of 0.03 % is no 0.0 %.
fn small(v: f64, unit: &str) -> String {
    if unit == "%" && v.is_finite() && v.abs() < 10. { format!("{v:.2} %") } else { text(v, unit) }
}

/// "Iin (mA)", "Iin [mA]", "Iin_mA" and "Iin mA" as a name and a unit.
fn head(cell: &str) -> (String, Option<(f64, &'static str)>) {
    // A degree sign of an old code page comes out as the mark for a letter that nobody could read.
    let c = cell.trim().replace('\u{fffd}', "°");
    let inside = c.strip_suffix([')', ']']).and_then(|r| r.rsplit_once(['(', '['])).or_else(|| c.rsplit_once([' ', '_', '/']));
    match inside.and_then(|(n, u)| Some((n.trim().to_string(), spec::unit(u.trim())?))) {
        Some((n, u)) => (n, Some(u)),
        None => (c, None),
    }
}

/// Why nothing of a table can pass when its last row has no line break. That row may end inside a number, and half a number is
/// a number too: `1.8` of `1.893939`.
const CUT: &str = "The last row has no line break, as in a file that was cut off. That row was not used. If the file is whole, add an empty line at its end.";

fn cut_off(bytes: &[u8]) -> Option<String> {
    (!quarter_report::ends_its_line(bytes)).then(|| CUT.to_string())
}

/// What a file held.
#[derive(Debug, Clone, PartialEq)]
pub enum Data {
    Table(table::Table),
    Loop(gain::Sweep),
    Wave(waves::Capture),
    Drawing(simulation::Drawing),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Source {
    pub file: File,
    pub sha256: String,
    /// Or why it was not read.
    pub data: Result<Data, String>,
    /// The reader of a capture that no real file has proven: see [`crate::proof::unproven`].
    pub unproven: Option<(String, String)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Converter {
    pub folder: String,
    pub spec: Spec,
    pub spec_sha256: String,
    pub sources: Vec<Source>,
    /// One for each line that asks something, in their order.
    pub found: Vec<Found>,
    /// What the drawing gives for each of them, or why it gives nothing. None where the line does not ask.
    pub simulated: Vec<Option<Result<f64, String>>>,
    /// Files of the folder that the specification does not name.
    pub others: Vec<String>,
}

fn bytes(p: &Path) -> Result<Vec<u8>, String> {
    let m = std::fs::metadata(p).map_err(|e| if e.kind() == std::io::ErrorKind::NotFound { "it is not in the folder".into() } else { e.to_string() })?;
    if !m.is_file() {
        return Err("it is no file".into());
    }
    if m.len() > MOST_BYTES {
        return Err("it is over 1 GB".into());
    }
    std::fs::read(p).map_err(|e| e.to_string())
}

/// Reads a folder and answers every line of its specification. An error is a folder or a specification that cannot be read.
pub fn converter(folder: &Path) -> Result<Converter, String> {
    if !folder.is_dir() {
        return Err(format!("{} is not a folder", folder.display()));
    }
    let raw = bytes(&folder.join(SPEC)).map_err(|e| format!("{SPEC}: {e}. It says what the converter has to do and which file holds what. An example is apps/voltage/examples/converter/{SPEC}"))?;
    let spec = spec::parse(std::str::from_utf8(&raw).map_err(|_| format!("{SPEC} is not a UTF-8 file, so it was not read. Save it as UTF-8 in your editor"))?)?;
    let mut sources: Vec<Source> = spec.files.iter().map(|f| {
        let (mut sha256, mut unproven) = (String::new(), None);
        let data = bytes(&quarter_engine::reach::beside(folder, &f.name)).and_then(|b| {
            sha256 = quarter_report::sha256(&b);
            match f.kind {
                Kind::Table => table::read(&b, &f.name, &spec).map(Data::Table),
                Kind::Loop => gain::read(&b, &f.name).map(Data::Loop),
                Kind::Simulation => simulation::read(&b, folder, &f.name).map(Data::Drawing),
                _ => {
                    unproven = crate::proof::unproven(&f.name, &b);
                    waves::read(&b, &f.name).map(Data::Wave)
                }
            }
        });
        Source { file: f.clone(), sha256, data, unproven }
    }).collect();
    // One capture saved under two names is no measurement of a second phase, also when only its heading or its line ends differ.
    let samples = |s: &Source| match &s.data { Ok(Data::Wave(c)) => c.traces.iter().map(|t| t.y.clone()).collect::<Vec<_>>(), _ => vec![] };
    for i in 1..sources.len() {
        let (before, rest) = sources.split_at_mut(i);
        let copy = before.iter().find(|o| rest[0].file.leg.is_some() && o.data.is_ok() && o.file.name != rest[0].file.name && (o.sha256 == rest[0].sha256 || rest[0].data.is_ok() && samples(o) == samples(&rest[0])));
        if let Some(o) = copy {
            rest[0].data = Err(format!("it is a copy of {}, so it is no capture of a different phase", o.file.name));
        }
    }
    let found = spec.wants.iter().map(|w| answer(w, &spec, &sources)).collect();
    let drawing = sources.iter().find(|x| x.file.kind == Kind::Simulation);
    let simulated = spec.wants.iter().map(|w| w.sim.as_ref().map(|m| match drawing.map(|d| (&d.file.name, &d.data)) {
        None => Err(format!("{SPEC} names no drawing for it. Add a line such as: file simulation buck.asc")),
        Some((name, Err(e))) => Err(format!("{name} was not read: {e}")),
        Some((_, Ok(Data::Drawing(d)))) => simulation::value(w, m, d),
        Some(_) => Err("the file is no drawing".into()),
    })).collect();
    let mut others: Vec<String> = std::fs::read_dir(folder).map_err(|e| format!("{}: {e}", folder.display()))?.flatten().take(10_000).map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| !n.starts_with('.') && n != SPEC && !n.to_lowercase().starts_with("readme") && !spec.files.iter().any(|f| f.name == *n)).collect();
    others.sort();
    Ok(Converter { folder: folder.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(), spec_sha256: quarter_report::sha256(&raw), spec, sources, found, simulated, others })
}

fn answer(w: &Want, s: &Spec, sources: &[Source]) -> Found {
    let kind = w.what.kind();
    let Some(src) = sources.iter().find(|x| w.is_from(&x.file)) else {
        let example = match kind {
            Kind::Table => "file table efficiency.csv",
            Kind::Loop => "file loop loop.csv phase margin",
            Kind::Start => "file start start.csv output VOUT input I(VIN)",
            Kind::Ripple => "file ripple ripple.csv output VOUT bandwidth 20 MHz",
            Kind::Switch => "file switch switch.csv node SW",
            Kind::Simulation => "file simulation buck.asc",
        };
        return Found::no(format!("{SPEC} names no file for it. Add a line such as: {example}"));
    };
    match &src.data {
        Err(e) => Found::no(format!("{} was not read: {e}.", src.file.name)),
        Ok(Data::Table(t)) => table::judge(w, s, t),
        Ok(Data::Loop(l)) => match gain::convention(l, &src.file) {
            Err(why) => Found::no(why),
            Ok(p) => gain::judge(w, &gain::margins(l, p)).only_seen(l.cut.clone()),
        },
        Ok(Data::Drawing(_)) => Found::no("A drawing is no measurement.".into()),
        Ok(Data::Wave(c)) => match kind {
            Kind::Start => waves::judge_start(w, c, &src.file, s),
            Kind::Ripple => waves::judge_ripple(w, c, &src.file, s),
            _ => waves::judge_switch(w, c, &src.file, s),
        },
    }
}

pub const USAGE: &str = "voltage converter FOLDER [--sign signoff.txt] [--to PAGE.html|TABLE.xlsx]... [--company NAME] [--json] [--force]\n         the report of a DC-DC converter measured on a bench: efficiency over load, line and load regulation, loop gain, start, ripple and switch node, held against converter.txt in the folder, which also names the files. For a motor bridge the folder may hold only gate drives, with a dead time limit at a named level (dead time >= 200 ns at 2.0 V) and one line for each phase (file switch u.csv gate CH5 CH6 phase U); exit codes: 0 all passed, 2 could not run, 3 a limit failed, 5 something not checked";

/// The command. The exit code is what it returns.
pub fn cli(args: impl Iterator<Item = String>) -> i32 {
    run(args).unwrap_or_else(|why| {
        eprintln!("{why}");
        2
    })
}

fn run(mut args: impl Iterator<Item = String>) -> Result<i32, String> {
    let usage = || format!("usage: {USAGE}");
    let (mut folder, mut to, mut company, mut json, mut force, mut sign) = (None, vec![], String::new(), false, false, None);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--to" => {
                let f = std::path::PathBuf::from(args.next().ok_or_else(usage)?);
                let kind = f.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
                if !["html", "htm", "xlsx"].contains(&kind.as_str()) {
                    return Err(format!("{} ends with neither .html nor .xlsx.", f.display()));
                }
                to.push((f, kind == "xlsx"));
            }
            "--company" => company = args.next().ok_or_else(usage)?,
            "--sign" => sign = Some(args.next().ok_or_else(usage)?),
            "--json" => json = true,
            "--force" => force = true,
            _ if a.starts_with("--") || folder.is_some() => return Err(usage()),
            _ => folder = Some(a),
        }
    }
    let folder = folder.ok_or_else(usage)?;
    let whole = std::path::absolute(&folder).unwrap_or_else(|_| folder.into());
    let c = converter(&whole).map_err(|e| format!("{}.", e.trim_end_matches('.')))?;
    let mut report = out::report(&c, &company);
    // Who measured, checked and approved it, and the statement in their words. A file that cannot be read stops here: nobody
    // hands in a page without the names that they asked for.
    if let Some(f) = &sign {
        let text = std::fs::read_to_string(f).map_err(|e| format!("{f} was not read: {e}."))?;
        quarter_report::sign::put(&mut report, f, &text, "Voltage")?;
    }
    // The answers first: a file that cannot be written must not hide them.
    if json {
        let mut j = out::json(&c);
        if let Some(s) = &report.sign {
            j["signed"] = serde_json::json!(s.signers.iter().map(|p| serde_json::json!({"role": p.role, "name": p.name, "date": p.date})).collect::<Vec<_>>());
            j["statement"] = serde_json::json!(quarter_report::sign::statement(&report));
        }
        println!("{j:#}");
    } else {
        print!("{}", out::words(&c));
        quarter_report::sign::statement(&report).into_iter().chain(report.sign_text()).for_each(|l| println!("{l}"));
    }
    let mut all = true;
    for (f, book) in &to {
        let bytes = if *book { quarter_report::book::book(&report) } else { Ok(quarter_report::page::page(&report).into_bytes()) };
        let wrote = bytes.and_then(|b| {
            let mut open = std::fs::OpenOptions::new();
            if force { open.write(true).create(true).truncate(true) } else { open.write(true).create_new(true) };
            open.open(f).and_then(|mut o| std::io::Write::write_all(&mut o, &b)).map_err(|e| if e.kind() == std::io::ErrorKind::AlreadyExists { "it is there already, and may have been handed in. Use --force to replace it, or name another file".into() } else { e.to_string() })
        });
        if let Err(e) = wrote {
            eprintln!("{} was not written: {e}.", f.display());
            all = false;
        }
    }
    Ok(if all { report.exit_code() } else { 2 })
}
