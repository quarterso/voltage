//! `voltage units FOLDER...`: one limit list held against several units, a folder of captures for each. For every limit the
//! smallest and the largest value over the units, their mean and spread, the worst unit and what is left to the limit.
//!
//! The spread is the sample standard deviation, s = √(Σ(x − mean)² / (n − 1)). It stands for the units that were measured and
//! says nothing sure about the others, so no yield and no capability index is made of it. One unit has no spread.
//! A unit that was not measured, a second capture of the same unit and a copy of a capture are never counted as one more.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use quarter_report::limits::range;
use quarter_report::{Answer, Cell, Part, Report, Source, Table, Verdict, exact, text};
use serde_json::json;

use crate::bench::{self, Bench, LIMITS};

pub const USAGE: &str = "usage: voltage units FOLDER [FOLDER]... [--limits FILE] [--to FILE.html|.xlsx]... [--force] [--json]\n         one folder of captures for each unit, or one folder that holds them: worst unit, spread and margin of every limit. All are held against one list: --limits, the limits.txt of the folder that holds them, or the same limits.txt in each; exit 3 when a unit fails, 5 when something was not checked or only one unit was measured, 2 refused";

/// One unit as it was measured.
pub struct Unit {
    pub name: String,
    pub bench: Result<Bench, String>,
    /// Why it is not one more unit: a copy, or a retest.
    pub again: Option<String>,
}

/// One limit on one channel, over all units.
pub struct Line {
    pub channel: String,
    /// The value that is nearest its limit, of each unit that has one.
    pub values: Vec<(String, f64)>,
    /// Units whose curve goes on beyond the screen: they are not in the statistics.
    pub beyond: Vec<String>,
    pub verdicts: Vec<Verdict>,
    pub worst: Vec<String>,
    pub margin: Option<f64>,
}

impl Line {
    fn mean(&self) -> f64 {
        self.values.iter().map(|v| v.1).sum::<f64>() / self.values.len() as f64
    }

    /// None of one unit: it has no spread.
    pub fn spread(&self) -> Option<f64> {
        let m = self.mean();
        (self.values.len() > 1).then(|| (self.values.iter().map(|v| (v.1 - m).powi(2)).sum::<f64>() / (self.values.len() - 1) as f64).sqrt())
    }

    fn ends(&self) -> (f64, f64) {
        self.values.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| (a.min(v.1), b.max(v.1)))
    }

    fn limit(&self) -> &Verdict {
        &self.verdicts[0]
    }

    /// How many times the spread lies between the mean and the nearer limit. None without a spread.
    fn away(&self) -> Option<f64> {
        let (m, s, v) = (self.mean(), self.spread().filter(|s| *s > 0.)?, self.limit());
        v.most.map(|x| x - m).into_iter().chain(v.least.map(|x| m - x)).min_by(f64::total_cmp).map(|d| d / s)
    }
}

/// What is left to the nearer limit, negative beyond it. Also of a value that is too close to call.
fn left(value: f64, v: &Verdict) -> Option<f64> {
    v.most.map(|m| m - value).into_iter().chain(v.least.map(|l| value - l)).min_by(f64::total_cmp)
}

/// The folders of the units: those that were given, or the folders inside the one that was given when it has no capture itself.
fn folders(given: &[PathBuf]) -> Result<(Vec<(String, PathBuf)>, Vec<String>), String> {
    let mut whole = vec![];
    for g in given {
        let p = quarter_report::place::real(g).map_err(|e| format!("{} was not opened: {e}", g.display()))?;
        if !p.is_dir() {
            return Err(format!("{} is not a folder. Give the folder of each unit", g.display()));
        }
        if whole.contains(&p) {
            return Err(format!("{} is given twice, and is one unit", g.display()));
        }
        whole.push(p);
    }
    let name = |p: &Path| p.file_name().map_or_else(|| p.display().to_string(), |n| n.to_string_lossy().into_owned());
    if let [one] = &whole[..] {
        let mut files = 0;
        let mut inside = vec![];
        for e in std::fs::read_dir(one).map_err(|e| format!("{}: {e}", one.display()))? {
            let p = e.map_err(|e| format!("{}: {e}", one.display()))?.path();
            if name(&p).starts_with('.') {
                continue;
            }
            if p.is_dir() { inside.push(p) } else if bench::looks_like_capture(&name(&p)) || crate::sealed::by_name(&name(&p)).is_some() || [".csv", ".tsv", ".isf", ".bin"].iter().any(|e| name(&p).to_lowercase().ends_with(e)) { files += 1 }
        }
        if !inside.is_empty() {
            inside.sort();
            let aside = if files > 0 { vec![format!("{files} capture{} beside the folders of the units: not of any unit, so not read", if files == 1 { "" } else { "s" })] } else { vec![] };
            return Ok((inside.into_iter().map(|p| (name(&p), p)).collect(), aside));
        }
    }
    let mut out: Vec<(String, PathBuf)> = whole.iter().map(|p| (name(p), p.clone())).collect();
    for i in 0..out.len() {
        // a/board and b/board are two units.
        if out.iter().filter(|o| o.0 == out[i].0).count() > 1 {
            out[i].0 = whole[i].display().to_string();
        }
    }
    Ok((out, vec![]))
}

/// The one list that all units are held against.
fn list(given: &[PathBuf], units: &[(String, PathBuf)], file: Option<&Path>) -> Result<String, String> {
    if let Some(f) = file {
        return quarter_report::read_file(f, crate::csv::LARGEST_CAPTURE).map_err(|e| format!("{} was not opened: {e}", f.display())).and_then(|b| String::from_utf8(b).map_err(|_| format!("{} is not a UTF-8 file", f.display())));
    }
    if let [one] = given {
        if units.iter().all(|u| u.1.parent() == quarter_report::place::real(one).ok().as_deref()) && one.join(LIMITS).exists() {
            return bench::read_limits(one);
        }
    }
    let own: Vec<(&str, String)> = units.iter().map(|(n, p)| Ok((n.as_str(), bench::read_limits(p)?))).collect::<Result<_, String>>()?;
    let Some((first, text)) = own.iter().find(|o| !o.1.trim().is_empty()) else {
        return Err(format!("There are no limits. Write a {LIMITS} beside the folders of the units, or give one with --limits"));
    };
    if let Some((n, _)) = own.iter().find(|o| !bench::same_limits(&o.1, text)) {
        return Err(format!("{n} and {first} have different limits in their {LIMITS}, so their values are not held against one thing. Give one list for all with --limits"));
    }
    Ok(text.clone())
}

pub struct Units {
    pub units: Vec<Unit>,
    pub lines: Vec<Line>,
    pub not_read: Vec<String>,
    pub limits: usize,
}

pub fn units(given: &[PathBuf], file: Option<&Path>) -> Result<Units, String> {
    let (found, mut not_read) = folders(given)?;
    let text = list(given, &found, file)?;
    bench::last_limit_open(&text)?;
    let ask = bench::limits(&text).map_err(|e| format!("The limits have errors, so nothing was checked:\n{e}"))?;
    let count = ask.limits.all.len();
    if count == 0 {
        return Err("There is no limit in the list, so there is nothing to hold the units against".into());
    }
    let mut units: Vec<Unit> = found.into_iter().map(|(name, p)| Unit { name, bench: bench::bench(&p, ask.clone()), again: None }).collect();
    for i in 0..units.len() {
        let (before, rest) = units.split_at_mut(i);
        let u = &mut rest[0];
        let Ok(b) = &u.bench else { continue };
        for o in before.iter() {
            let Ok(a) = &o.bench else { continue };
            let copy = b.files.iter().filter(|f| !f.sha256.is_empty()).find(|f| a.files.iter().any(|g| g.sha256 == f.sha256));
            let serial = b.setup.unit.trim();
            if let Some(f) = copy {
                u.again = Some(format!("{} is the same capture as in {}, byte for byte. One of the two units was not measured", f.name, o.name));
            } else if !serial.is_empty() && serial.eq_ignore_ascii_case(a.setup.unit.trim()) {
                u.again = Some(format!("It has the same serial as {}, {serial}: a second capture of one unit is not one more unit", o.name));
            }
            if u.again.is_some() { break }
        }
    }
    for u in &units {
        match &u.bench {
            Err(e) => not_read.push(format!("{}: {e}.", u.name)),
            Ok(b) => {
                not_read.extend(b.files.iter().filter_map(|f| f.refused.as_ref().map(|e| format!("{}, {}: {e}.", u.name, f.name))));
                not_read.extend(b.unnamed().iter().map(|n| format!("{}, {n}: not named .csv or .tsv, so it was not read.", u.name)));
                if b.power_from.is_some() {
                    not_read.push(format!("{}: its power budget is not held here. Use voltage bench for it.", u.name));
                }
            }
        }
    }
    let mut lines = vec![];
    for k in 0..count {
        lines.extend(over(&units, k, &ask.limits.all[k]));
    }
    Ok(Units { units, lines, not_read, limits: count })
}

/// The lines of one limit: one for each channel that it means in any unit.
fn over(units: &[Unit], k: usize, l: &quarter_report::limits::Limit) -> Vec<Line> {
    let mut names: Vec<String> = vec![];
    for b in units.iter().filter_map(|u| u.bench.as_ref().ok()) {
        for v in b.verdicts.iter().filter(|v| v.limit == k) {
            if let Some(r) = v.row {
                if !names.iter().any(|n| bench::same_name(n, &b.rows[r].channel)) {
                    names.push(b.rows[r].channel.clone());
                }
            }
        }
    }
    // A plain name means one channel in each unit, whatever its file calls it: "1" and "CH1".
    if names.is_empty() || !l.of.contains('*') {
        names = vec![l.of.clone()];
    }
    names.into_iter().map(|channel| {
        let mut line = Line { channel: channel.clone(), values: vec![], beyond: vec![], verdicts: vec![], worst: vec![], margin: None };
        for u in units {
            let blank = |why: String| Verdict { place: vec![u.name.clone(), String::new(), channel.clone()], what: crate::bench_out::named(l), value: None, found: String::new(), least: l.least, most: l.most, unit: l.unit.clone(), answer: Answer::NotChecked(why) };
            let b = match &u.bench {
                Ok(b) => b,
                Err(e) => { line.verdicts.push(blank(format!("This unit was not measured: {e}."))); continue }
            };
            let all = crate::bench_out::verdicts(b);
            let mine: Vec<(&bench::Verdict, Verdict)> = b.verdicts.iter().zip(all).filter(|(v, _)| v.limit == k && (!l.of.contains('*') || v.row.is_none_or(|r| bench::same_name(&channel, &b.rows[r].channel)))).map(|(v, x)| (v, x.1)).collect();
            if mine.is_empty() {
                line.verdicts.push(blank(format!("This unit has no {channel}.")));
                continue;
            }
            let mut nearest: Option<(f64, f64)> = None;
            let mut beyond = false;
            for (v, mut x) in mine {
                x.place.insert(0, u.name.clone());
                if let Some(why) = u.again.as_ref().filter(|_| x.answer != Answer::Crossed) {
                    x.answer = Answer::NotChecked(format!("{why}."));
                }
                match x.value.filter(|n| n.is_finite()) {
                    Some(_) if v.seen => beyond = true,
                    Some(n) => {
                        if let Some(m) = left(n, &x).filter(|m| nearest.is_none_or(|(_, a)| *m < a)) {
                            nearest = Some((n, m));
                        }
                    }
                    None => {}
                }
                line.verdicts.push(x);
            }
            if beyond {
                line.beyond.push(u.name.clone());
            } else if let Some((n, m)) = nearest.filter(|_| u.again.is_none()) {
                line.values.push((u.name.clone(), n));
                let edge = 1e-9 * m.abs().max(n.abs());
                match line.margin {
                    Some(a) if (m - a).abs() <= edge => line.worst.push(u.name.clone()),
                    Some(a) if m > a => {}
                    _ => (line.margin, line.worst) = (Some(m), vec![u.name.clone()]),
                }
            }
        }
        line
    }).collect()
}

impl Units {
    /// Every answer, and for each limit that has fewer than two units one that says that it has no spread.
    fn verdicts(&self) -> Vec<Verdict> {
        self.lines.iter().flat_map(|l| {
            let few = (l.values.len() < 2).then(|| Verdict { place: vec!["All units".into(), String::new(), l.channel.clone()], what: format!("Spread of {}", l.limit().what), value: None, found: String::new(), least: None, most: None, unit: String::new(), answer: Answer::NotChecked(format!("{} with a value. A spread needs two or more.", match l.values.len() { 0 => "No unit".to_string(), n => format!("{n} unit") })) });
            l.verdicts.iter().cloned().chain(few)
        }).collect()
    }

    fn summary(&self) -> String {
        let measured = self.units.iter().filter(|u| u.bench.is_ok() && u.again.is_none()).count();
        format!("{measured} of {} units measured, {} limit{}.", self.units.len(), self.limits, if self.limits == 1 { "" } else { "s" })
    }

    pub fn report(&self, company: &str) -> Report {
        let mut r = Report {
            title: "Statistics across units".into(),
            company: company.into(),
            made_by: format!("Voltage {}", env!("CARGO_PKG_VERSION")),
            date: quarter_report::today(),
            summary: self.summary(),
            places: vec!["Unit".into(), "File".into(), "Channel".into()],
            verdicts: self.verdicts(),
            margins: true,
            not_read: self.not_read.clone(),
            only_unread: true,
            limits: self.limits,
            how: vec![
                "Spread is the sample standard deviation over the units that were measured: s = √(Σ(x − mean)² / (n − 1)). It says nothing sure about units that were not measured, and no yield is made of it.".into(),
                "Of several captures of one channel of a unit, the value nearest its limit counts for the unit. A value that is too close to its limit to call is still in the statistics. A value that is only what was seen of a clipped curve is not.".into(),
                "Every value is measured as voltage bench does it, with its uncertainty. The uncertainty of the scope is in the spread too.".into(),
                self.units.iter().find_map(|u| u.bench.as_ref().ok()).map_or(bench::Rule::Strict, |b| b.rule).says().into(),
            ],
            sources: self.units.iter().filter_map(|u| Some((u, u.bench.as_ref().ok()?))).flat_map(|(u, b)| b.files.iter().filter(|f| !f.sha256.is_empty()).map(move |f| Source { name: format!("{}/{}", u.name, f.name), sha256: f.sha256.clone() })).collect(),
            last_word: "This report shows what the captures contain. Whether the units are acceptable is the engineer's decision.".into(),
            unproven: crate::proof::once(self.units.iter().filter_map(|u| u.bench.as_ref().ok()).flat_map(|b| &b.files).filter(|f| f.refused.is_none()).filter_map(|f| f.unproven.as_ref())),
            ..Report::default()
        };
        r.parts.push(Part::Sheet(self.table()));
        r.parts.push(Part::Table(self.table()));
        let notes: Vec<String> = self.notes();
        if !notes.is_empty() {
            r.parts.push(Part::Head("Notes of the captures".into()));
            r.parts.push(Part::List(notes));
        }
        r
    }

    /// What to look at before a PASS is trusted comes last. A copy or a retest passes nothing here, so it has none.
    fn notes(&self) -> Vec<String> {
        let read = || self.units.iter().filter_map(|u| Some((u, u.bench.as_ref().ok()?)));
        let mut all: Vec<String> = read().flat_map(|(u, b)| b.files.iter().flat_map(move |f| f.notes.iter().map(move |n| format!("{}, {}: {n}", u.name, f.name)))).collect();
        for (u, b) in read().filter(|(u, _)| u.again.is_none()) {
            all.extend(crate::bench_out::warnings(b).into_iter().map(|(f, w)| format!("{}, {f}: {w}", u.name)));
        }
        all
    }

    fn table(&self) -> Table {
        let cell = |v: Option<f64>, u: &str| v.filter(|v| v.is_finite()).map_or(Cell::Empty, |v| Cell::Text(exact_enough(v, u)));
        Table {
            title: "Across units".into(),
            head: ["Channel", "Measurement", "Limit", "Units", "Smallest", "Largest", "Mean", "Spread s", "Worst unit", "Margin of the worst", "Nearer limit is away"].map(String::from).into(),
            rows: self.lines.iter().map(|l| {
                let (v, u) = (l.limit(), l.limit().unit.as_str());
                let some = !l.values.is_empty();
                let (lo, hi) = l.ends();
                vec![l.channel.as_str().into(), v.what.as_str().into(), range(v.least, v.most, u).into(), Cell::Value(l.values.len() as f64, ""), cell(some.then_some(lo), u), cell(some.then_some(hi), u), cell(some.then(|| l.mean()), u), cell(l.spread(), u), l.worst.join(", ").into(), cell(l.margin, u), l.away().map_or(Cell::Empty, |a| Cell::Text(format!("{a:.2} s")))]
            }).collect(),
        }
    }

    pub fn words(&self) -> String {
        let r = self.report("");
        let mut s = format!("{}\n{}\n", r.headline(), self.summary());
        for l in &self.lines {
            let (v, u, n) = (l.limit(), l.limit().unit.as_str(), l.values.len());
            s += &format!("{} {}, limit {}: ", l.channel, v.what, range(v.least, v.most, u));
            if n == 0 {
                s += "no unit has a value.\n";
                continue;
            }
            let (lo, hi) = l.ends();
            s += &format!("{n} unit{}, {} to {}, mean {}, {}. Worst: {}, {} to the limit{}.", if n == 1 { "" } else { "s" }, exact_enough(lo, u), exact_enough(hi, u), exact_enough(l.mean(), u), l.spread().map_or("one unit has no spread".into(), |d| format!("s {}", exact_enough(d, u))), l.worst.join(", "), l.margin.map_or("nothing".into(), |m| exact_enough(m, u)), l.away().map_or(String::new(), |a| format!("; the nearer limit is {a:.2} s from the mean")));
            if !l.beyond.is_empty() {
                s += &format!(" Not in it, because the curve goes on beyond the screen: {}.", l.beyond.join(", "));
            }
            s += "\n";
        }
        s += &crate::cmd::lines(&r);
        self.not_read.iter().for_each(|n| s += &format!("[not read]    {n}\n"));
        self.notes().iter().for_each(|n| s += &format!("[note]        {n}\n"));
        s
    }

    pub fn json(&self) -> serde_json::Value {
        let r = self.report("");
        json!({
            "made_by": r.made_by, "units": self.units.iter().map(|u| json!({"name": u.name, "not_measured": u.bench.as_ref().err(), "not_one_more": u.again})).collect::<Vec<_>>(),
            "across": self.lines.iter().map(|l| {
                let (v, some, (lo, hi)) = (l.limit(), !l.values.is_empty(), l.ends());
                json!({"channel": l.channel, "what": v.what, "least": v.least, "most": v.most, "unit": v.unit, "n": l.values.len(), "smallest": some.then_some(lo), "largest": some.then_some(hi), "mean": some.then(|| l.mean()), "s": l.spread(), "worst": l.worst, "margin": l.margin, "nearer_limit_in_s": l.away(), "values": l.values.iter().map(|(n, x)| (n.clone(), json!(x))).collect::<BTreeMap<_, _>>(), "beyond_the_screen": l.beyond})
            }).collect::<Vec<_>>(),
            "checks": self.verdicts().iter().map(|v| json!({"unit": v.place[0], "file": v.place[1], "channel": v.place[2], "what": v.what, "value": v.value, "found": v.found, "verdict": v.answer.word(), "why": v.answer.why()})).collect::<Vec<_>>(),
            "not_read": self.not_read, "notes": self.notes(), "headline": r.headline(), "exit_code": r.exit_code(),
        })
    }
}

pub fn cli(args: impl Iterator<Item = String>) -> i32 {
    crate::cmd::code(command(args))
}

fn command(mut args: impl Iterator<Item = String>) -> Result<i32, String> {
    let (mut given, mut file, mut o) = (vec![], None::<PathBuf>, crate::cmd::Opts::default());
    while let Some(a) = args.next() {
        match a.as_str() {
            "--limits" => file = Some(crate::cmd::next(&a, &mut args)?.into()),
            _ if o.take(&a, &mut args)? => {}
            x if x.starts_with("--") => return Err(format!("\"{x}\" is not known here. {USAGE}")),
            _ => given.push(PathBuf::from(a)),
        }
    }
    if given.is_empty() {
        return Err(USAGE.into());
    }
    let u = units(&given, file.as_deref())?;
    o.end(&u.report(&o.company), &u.words(), &u.json())
}

/// Four digits: the spread of units is often in the third.
pub(crate) fn exact_enough(v: f64, unit: &str) -> String {
    let four = if v == 0. { 0. } else { let k = 10f64.powi(3 - v.abs().log10().floor() as i32); (v * k).round() / k };
    if unit.is_empty() { text(four, unit) } else { exact(four, unit) }
}
