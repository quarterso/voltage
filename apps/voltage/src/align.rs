//! `voltage align A.csv B.csv --on EN --level 1.65 --to ALIGNED.csv` (row 104): several captures of a power sequence put on
//! one time axis. Each capture has the trigger signal; its first edge through the level is time 0 in all of them.

use std::io::Write;
use std::path::{Path, PathBuf};

use quarter_report::gaps;
use serde_json::json;

use crate::answers::line;
use crate::scope::Capture;

pub const USAGE: &str = "usage: voltage align A.csv B.csv [C.csv]... --on CHANNEL --level VOLTS [--fall] [--mark CHANNEL=VOLTS]... --to ALIGNED.csv [--force] [--json]\n         puts captures that share a trigger signal on one time axis: its first rising edge (--fall: falling) through the level is time 0. The file written has the time that all captures cover, at the samples of the finest one; between the samples of the others the line is straight. --mark says when a channel first rises (with --fall: falls) through a voltage, earliest first; exit codes: 0 written, 2 could not run, 5 written, and a mark was not reached";

/// When a signal first rises through a level, between its two samples. The error says why that cannot be told.
pub fn crossing(time: &[f64], y: &[f64], level: f64, fall: bool) -> Result<f64, String> {
    let k = if fall { -1. } else { 1. };
    let level = level * k;
    let side = if fall { "below" } else { "above" };
    let most = gaps::longest_step(time);
    if !y.first().is_some_and(|v| v.is_finite() && v * k < level) {
        return Err(format!("it begins at or {side} the level, so its first edge is before the capture"));
    }
    for i in 1..y.len().min(time.len()) {
        if !y[i].is_finite() {
            return Err("it has a sample with no number before the edge".into());
        }
        let (a, b) = (y[i - 1] * k, y[i] * k);
        if a < level && b >= level {
            if time[i] - time[i - 1] > most {
                return Err("samples are missing where it passes through the level, so when it did is not known".into());
            }
            return Ok(time[i - 1] + (level - a) / (b - a) * (time[i] - time[i - 1]));
        }
    }
    Err("it does not pass through the level".into())
}

struct One {
    name: String,
    capture: Capture,
    /// Shifted so that the trigger is 0.
    time: Vec<f64>,
    /// A step longer than this has samples missing in it.
    most: f64,
}

fn open(path: &str) -> Result<Capture, String> {
    let bytes = quarter_report::read_file(path, crate::csv::LARGEST_CAPTURE).map_err(|e| format!("{path} was not opened: {e}"))?;
    if let Some(why) = crate::work::cut_off(&bytes) {
        return Err(format!("{path}: {why}"));
    }
    let (c, _) = crate::scope::read_table_text(&String::from_utf8_lossy(&bytes)).map_err(|e| format!("{path}: {}", e.message))?;
    if !c.whole {
        return Err(format!("{path} is not whole: it was cut off"));
    }
    if c.time_unit.as_deref() != Some("s") {
        return Err(format!("{path}: its times are not seconds"));
    }
    if let Some(why) = crate::scope::time_differs(&c.notes).or_else(|| crate::scope::torn(&c.notes)) {
        return Err(format!("{path}: {why}"));
    }
    if c.time.len() < 2 || c.time.windows(2).any(|w| !(w[1] > w[0])) {
        return Err(format!("{path}: its times do not rise from one sample to the next"));
    }
    Ok(c)
}

fn step(time: &[f64]) -> f64 {
    let mut d: Vec<f64> = time.windows(2).map(|w| w[1] - w[0]).collect();
    d.sort_by(f64::total_cmp);
    d[d.len() / 2]
}

/// The value at a time: a sample, or the straight line between two; NaN outside and in a hole (a step longer than `most`), so
/// that no value is written that nobody measured.
fn at(time: &[f64], y: &[f64], t: f64, near: f64, most: f64) -> f64 {
    let j = time.partition_point(|x| *x < t - near);
    match time.get(j) {
        Some(x) if (x - t).abs() <= near => y[j],
        Some(x) if j > 0 && x - time[j - 1] <= most => y[j - 1] + (t - time[j - 1]) / (x - time[j - 1]) * (y[j] - y[j - 1]),
        _ => f64::NAN,
    }
}

fn channel<'a>(c: &'a Capture, name: &str, path: &str) -> Result<&'a [f64], String> {
    let found: Vec<_> = c.channels.iter().filter(|x| x.name.eq_ignore_ascii_case(name)).collect();
    match found.as_slice() {
        [one] => Ok(one.samples.as_slice()),
        _ => Err(format!("{path} has {} channels called {name}", found.len())),
    }
}

pub fn cli(args: impl Iterator<Item = String>) -> i32 {
    crate::cmd::code(run(args))
}

fn run(mut args: impl Iterator<Item = String>) -> Result<i32, String> {
    let (mut files, mut on, mut level, mut to, mut marks) = (vec![], None, None, None, vec![]);
    let (mut fall, mut force, mut as_json) = (false, false, false);
    let volts = |v: &str| v.trim().parse::<f64>().ok().filter(|v| v.is_finite()).ok_or_else(|| format!("{v} is not a number of volts"));
    while let Some(a) = args.next() {
        match a.as_str() {
            "--on" => on = Some(crate::cmd::next(&a, &mut args)?),
            "--level" => level = Some(volts(&crate::cmd::next(&a, &mut args)?)?),
            "--mark" => {
                let m = crate::cmd::next(&a, &mut args)?;
                let (name, v) = m.rsplit_once('=').ok_or("--mark is CHANNEL=VOLTS")?;
                marks.push((name.to_string(), volts(v)?));
            }
            "--to" => to = Some(PathBuf::from(crate::cmd::next(&a, &mut args)?)),
            "--fall" => fall = true,
            "--force" => force = true,
            "--json" => as_json = true,
            x if x.starts_with("--") => return Err(USAGE.into()),
            _ => files.push(a),
        }
    }
    let (Some(on), Some(level), Some(to)) = (on, level, to) else { return Err(USAGE.into()) };
    if files.len() < 2 {
        return Err(USAGE.into());
    }
    if !to.extension().is_some_and(|e| e.eq_ignore_ascii_case("csv")) {
        return Err(format!("{} does not end with .csv", to.display()));
    }
    if let Ok(there) = to.canonicalize() {
        if files.iter().any(|f| Path::new(f).canonicalize().is_ok_and(|p| p == there)) {
            return Err(format!("{} is one of the captures, and is never written over", to.display()));
        }
    }
    let mut all: Vec<One> = vec![];
    for f in &files {
        let capture = open(f)?;
        let t0 = crossing(&capture.time, channel(&capture, &on, f)?, level, fall).map_err(|e| format!("{f}: {on}: {e}"))?;
        let time: Vec<f64> = capture.time.iter().map(|t| t - t0).collect();
        let mut name = Path::new(f).file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if all.iter().any(|o| o.name == name) {
            name = format!("{name} {}", all.len() + 1);
        }
        let most = gaps::longest_step(&time);
        all.push(One { name, capture, time, most });
    }
    let finest = all.iter().min_by(|a, b| step(&a.time).total_cmp(&step(&b.time))).ok_or(USAGE)?;
    let near = step(&finest.time) * 1e-6;
    let from = all.iter().map(|o| o.time[0]).fold(f64::NEG_INFINITY, f64::max);
    let until = all.iter().map(|o| o.time[o.time.len() - 1]).fold(f64::INFINITY, f64::min);
    let grid: Vec<f64> = finest.time.iter().copied().filter(|t| *t >= from - near && *t <= until + near).collect();
    if grid.len() < 2 {
        return Err("the captures have no time in common".into());
    }
    // The name of each column: the channel, and the file too when more than one file has a channel of this name.
    let mut columns: Vec<(String, &One, usize)> = vec![];
    for o in &all {
        for (i, c) in o.capture.channels.iter().enumerate() {
            let shared = all.iter().flat_map(|x| &x.capture.channels).filter(|x| x.name.eq_ignore_ascii_case(&c.name)).count() > 1;
            let name = if shared { format!("{} {}", c.name, o.name) } else { c.name.clone() };
            columns.push((name, o, i));
        }
    }
    let heads: Vec<String> = std::iter::once("Time (s)".to_string())
        .chain(columns.iter().map(|(name, o, i)| match &o.capture.channels[*i].unit {
            Some(u) => format!("{name} ({u})"),
            None => name.clone(),
        }))
        .collect();
    let mut text = line(&heads.iter().map(String::as_str).collect::<Vec<_>>());
    for t in &grid {
        let mut cells = vec![format!("{t}")];
        cells.extend(columns.iter().map(|(_, o, i)| {
            let v = at(&o.time, &o.capture.channels[*i].samples, *t, near, o.most);
            if v.is_finite() { format!("{v}") } else { String::new() }
        }));
        text += &line(&cells.iter().map(String::as_str).collect::<Vec<_>>());
    }
    let (mut marked, mut missed) = (vec![], vec![]);
    for (name, v) in &marks {
        let found: Vec<_> = columns.iter().filter(|c| c.0.eq_ignore_ascii_case(name)).collect();
        let [(column, o, i)] = found.as_slice() else { return Err(format!("--mark {name}: the channels are {}", columns.iter().map(|c| c.0.as_str()).collect::<Vec<_>>().join(", "))) };
        match crossing(&o.time, &o.capture.channels[*i].samples, *v, fall) {
            Ok(t) => marked.push((column.clone(), *v, t)),
            Err(e) => missed.push(format!("{column} through {v} V: {e}")),
        }
    }
    marked.sort_by(|a, b| a.2.total_cmp(&b.2));
    let mut open = std::fs::OpenOptions::new();
    if force { open.write(true).create(true).truncate(true) } else { open.write(true).create_new(true) };
    open.open(&to).and_then(|mut o| o.write_all(text.as_bytes())).map_err(|e| format!("{} was not written: {e}. A file that is there is replaced with --force only", to.display()))?;
    if as_json {
        println!("{:#}", json!({"written": to.display().to_string(), "rows": grid.len(), "from_s": grid[0], "until_s": grid[grid.len() - 1], "marks": marked.iter().map(|m| json!({"channel": m.0, "volts": m.1, "seconds": m.2})).collect::<Vec<_>>(), "not_checked": missed}));
    } else {
        println!("Written: {}, {} rows from {:.9} s to {:.9} s. Time 0 is the first {} edge of {on} through {level} V in each capture.", to.display(), grid.len(), grid[0], grid[grid.len() - 1], if fall { "falling" } else { "rising" });
        for (name, v, t) in &marked {
            println!("{name} {} through {v} V at {t:.9} s.", if fall { "falls" } else { "rises" });
        }
        missed.iter().for_each(|m| println!("[not checked] {m}."));
    }
    Ok(if missed.is_empty() { 0 } else { 5 })
}
