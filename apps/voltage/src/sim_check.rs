//! Limits on a simulation (next version, feature 3): the same limit lines as `voltage bench`, held against what the
//! drawing worked out. `V(out) max <= 3.6 V` measures a curve as a scope capture is measured. `t63 value 0.9..1.1 ms`
//! holds a `.meas`, or a value at rest. A curve, a net or a `.meas` that is not there is "not checked", never a pass.
//!
//! Exit codes as `voltage bench`: 0 passed, 3 failed, 5 something not checked, 2 could not run.

use quarter_report::limits::{Answer as Held, Known, Limit, Limits, Verdict, fits, hold};
use quarter_schematic::{Item, Sheet};
use quarter_spice::{Plot, meas, step};

use crate::bench::{What, cycles};
use crate::measure::{measure, rises};
use crate::work::Answer;

/// The measurement word for a single number: a `.meas`, or a value at rest.
pub const VALUE: &str = "Value";

/// What a limit on a simulation can ask for: what bench measures, and a value.
pub fn known() -> Vec<Known> {
    let mut k = crate::bench::known();
    k.push(Known { name: VALUE, also: &["is", "equals"], unit: None });
    k
}

/// Reads the limit lines. One line that cannot be read refuses them all, with its number.
pub fn limits(text: &str) -> Result<Limits, String> {
    // The mean and the spread of the cycles are asked for on a capture only.
    Limits::read(text, &known(), unit).map_err(|e| cycles::shorter(&e, ""))
}

/// A unit of a limit on a simulation. Beside those of an instrument, a `.meas` can be a gain in dB, a phase, a plain ratio
/// (`x` or `V/V`), an energy or a charge.
fn unit(s: &str) -> Option<(f64, &'static str)> {
    let t = s.trim();
    match t {
        "dB" | "db" | "DB" => return Some((1., "dB")),
        "deg" | "degrees" | "°" => return Some((1., "°")),
        "x" | "V/V" | "A/A" | "times" => return Some((1., "")),
        _ => {}
    }
    let (first, rest) = t.split_at(t.chars().next()?.len_utf8());
    let plain = match rest {
        "J" => "J",
        // A bare C is a degree Celsius.
        "C" => "C",
        "" if first == "J" => return Some((1., "J")),
        _ => return crate::scope::unit(t),
    };
    let scale = match first { "p" => 1e-12, "n" => 1e-9, "u" | "µ" | "μ" => 1e-6, "m" => 1e-3, "k" if plain == "J" => 1e3, _ => return crate::scope::unit(t) };
    Some((scale, plain))
}

/// Where the limits of a drawing are kept: beside it, as `filter.limits.txt` beside `filter.asc`.
pub fn beside(drawing: &std::path::Path) -> std::path::PathBuf {
    drawing.with_extension("limits.txt")
}

/// The limits file beside a drawing as a check read it. The window keeps the limits of a drawing there, so a check that leaves
/// it out can pass a drawing that fails in the window.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Beside {
    /// `filter.limits.txt`, without its folder.
    pub name: String,
    /// Empty when the file could not be opened.
    pub sha256: String,
    pub limits: Limits,
    /// What could not be read: the file, or some of its lines. Each is Not checked.
    pub unread: Vec<Verdict>,
}

/// A line that says that something was not checked, and why.
pub fn not_checked(place: String, why: String) -> Verdict {
    Verdict { place: vec![place], what: String::new(), value: None, found: String::new(), least: None, most: None, unit: String::new(), answer: Held::NotChecked(why) }
}

impl Beside {
    /// `read` has the bytes of the file, or why it could not be opened.
    pub fn new(name: &str, read: Result<Vec<u8>, String>) -> Beside {
        let mut b = Beside { name: name.to_string(), ..Beside::default() };
        let bytes = match read {
            Ok(bytes) => bytes,
            Err(why) => {
                b.unread.push(not_checked(name.to_string(), format!("The limits in this file could not be read: {}.", why.trim_end_matches('.'))));
                return b;
            }
        };
        b.sha256 = quarter_report::sha256(&bytes);
        let Ok(text) = String::from_utf8(bytes) else {
            b.unread.push(not_checked(name.to_string(), "The limits in this file could not be read: it is not a UTF-8 text file. Save it as UTF-8 in your editor.".to_string()));
            return b;
        };
        // As in the window: a line that cannot be read does not remove the others. It is Not checked, and so nothing passes.
        let (limits, bad) = read_lines(text.trim_start_matches('\u{feff}'));
        b.limits = limits;
        b.unread = bad.into_iter().map(|(n, why)| not_checked(format!("{name} line {n}"), format!("This limit could not be read: {}.", why.trim_end_matches('.')))).collect();
        b
    }

    /// Where these limits are from, for the answer. `named` is the limits file that was named, if there is one.
    pub fn says(&self, named: Option<&str>) -> String {
        let (n, bad) = (self.limits.all.len(), self.unread.len());
        if n == 0 && bad > 0 {
            return format!("The limits in {}, beside the drawing, could not be read and were not checked.", self.name);
        }
        let mut said = format!("Limits file beside the drawing: {}, {n} {}.", self.name, if n == 1 { "limit" } else { "limits" });
        if bad > 0 {
            said += &format!(" {bad} of its lines could not be read.");
        }
        if let Some(named) = named {
            said += &format!(" Its limits were checked together with those in {named}.");
        }
        said
    }
}

/// Reads the limits file beside a drawing. None only when there is none: one that cannot be opened comes back as unread.
pub fn read_beside(drawing: &std::path::Path) -> Option<Beside> {
    let file = beside(drawing);
    let name = file.file_name()?.to_string_lossy().into_owned();
    // A link to a file that is not there is asked for by itself: its limits are not checked, which is not the same as no limits.
    if std::fs::symlink_metadata(&file).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound) {
        return None;
    }
    // The text of a link is looked at before it is followed: on Windows, asking for \\host\share signs in there.
    let folder = drawing.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(std::path::Path::new("."));
    let walked = quarter_report::place::real(folder).and_then(|home| quarter_engine::reach::through_links(&home, &home.join(file.file_name().unwrap_or_default())));
    if matches!(walked, Ok(None)) {
        return Some(Beside::new(&name, Err("it is a link to a different drive or computer".to_string())));
    }
    let read = match std::fs::metadata(&file) {
        // To open a pipe can wait for ever.
        Ok(m) if !m.is_file() => Err("it is not a file".to_string()),
        _ => quarter_report::read_file(&file, crate::csv::LARGEST_CAPTURE).map_err(|e| e.to_string()),
    };
    Some(Beside::new(&name, read))
}

/// Adds the limits beside a drawing to those that are there. The rule for more than one source is that no limit is left out: the
/// file that was named, the file beside the drawing and the lines in the drawing are all checked. A limits file that was named
/// and has the same content (`sha256`), or is that file, counts once: None then.
pub fn together(limits: &mut Limits, beside: Option<Beside>, named_sha256: Option<&str>) -> Option<Beside> {
    let b = beside.filter(|b| b.sha256.is_empty() || named_sha256 != Some(b.sha256.as_str()))?;
    if limits.title.is_empty() {
        limits.title = b.limits.title.clone();
    }
    limits.all.extend(b.limits.all.iter().cloned());
    Some(b)
}

/// The limits of a text that is still being written, line by line: those that can be read are held, the others come
/// back with their line number and the reason, so one half-typed line does not take the others away.
pub fn read_lines(text: &str) -> (Limits, Vec<(usize, String)>) {
    let (mut all, mut bad) = (Limits::default(), vec![]);
    for (i, line) in text.lines().enumerate() {
        let t = line.trim();
        if let Some(h) = t.strip_prefix('#') {
            if all.title.is_empty() {
                all.title = h.trim().into();
            }
            continue;
        }
        if t.is_empty() {
            continue;
        }
        match limits(t) {
            Ok(l) => all.all.extend(l.all),
            Err(e) => {
                let why = e.split_once("\": ").map_or(e.clone(), |x| x.1.to_string());
                // A limit still being typed has no number yet: said so, and not as a quote of nothing.
                bad.push((i + 1, if why.starts_with("\"\" ") { "the limit has no number yet".to_string() } else { why }));
            }
        }
    }
    (all, bad)
}

/// The limits written in the drawing itself, as SPICE comment lines that LTspice ignores:
/// `* limit t63 value 0.9..1.1 ms`. After the word `limit` stands a line of the limits language, as in a limits file.
/// `netlist` is what the drawing worked out as (its `Answer::netlist`); the comment is a directive text on the sheet.
/// A line that cannot be read comes back with its reason, and is never left out: the caller refuses or says so.
pub fn in_drawing(netlist: &str) -> (Vec<Limit>, Vec<(String, String)>) {
    let (mut all, mut bad) = (vec![], vec![]);
    for line in netlist.lines() {
        let Some(text) = own(line) else { continue };
        match read_lines(text) {
            (l, b) if b.is_empty() && !l.all.is_empty() => all.extend(l.all),
            (_, b) => bad.push((text.to_string(), b.first().map_or_else(|| "the limit is empty".to_string(), |b| b.1.clone()))),
        }
    }
    (all, bad)
}

/// What stands after the word in a line `* limit ...`, or None when it is another line.
fn own(line: &str) -> Option<&str> {
    let rest = line.trim().strip_prefix('*')?.trim_start();
    let word = rest.get(..5).filter(|w| w.eq_ignore_ascii_case("limit"))?;
    let text = &rest[word.len()..];
    // "limits of the filter" and "limited" are prose. "limit" alone, or followed by a space, is a limit.
    (text.is_empty() || text.starts_with(char::is_whitespace)).then(|| text.trim())
}

const ALIKE: &str = "It looks like a limit, and it is not read as one. A limit in the drawing is a SPICE directive that starts with `* limit`, such as `* limit t63 value 0.9..1.1 ms`. To switch a limit off, write `* note` in its place. If it is only a remark, say it in other words.";
const HEADING: &str = "It looks like the heading of a list of limits, and no limit was read from the drawing. Each limit is a line of a SPICE directive that starts with `* limit`, such as `* limit t63 value 0.9..1.1 ms`.";

/// The texts on the sheet that look like a limit, or like a heading over limits, and that [`in_drawing`] does not read: a
/// comment (`;* limit ...`), one behind a directive, another spelling (`* limits ...`, `* limt ...`), a line under such a
/// heading. Each is Not checked, or a limit that somebody wrote would be left out without a word. `* limit` with a number is
/// one in any words, also as `* limit: ...`, and so is the word with a number and a `.meas` or a voltage. "limits of the filter",
/// "Limit switch S1, 24 V" and "Limit the input to < 30 V" stay prose.
pub fn alike(s: &Sheet) -> Vec<Verdict> {
    let (mut out, mut headings, mut read) = (vec![], vec![], 0);
    let names = meas_names(s);
    for i in &s.items {
        let Item::Text { text, command, .. } = i else { continue };
        // Whether a line above in the same text began with the word.
        let mut under = false;
        for line in text.lines().map(str::trim) {
            let starred = line.starts_with('*');
            if *command && starred && own(line).is_some() {
                read += 1;
                continue;
            }
            let body = line.trim_start_matches(|c: char| c.is_whitespace() || "*;.".contains(c));
            let (word, rest) = body.split_at(body.find(|c: char| c.is_whitespace() || ":=.,".contains(c)).unwrap_or(body.len()));
            let named = nearly_limit(&word.to_lowercase());
            // Any other line of a directive is a command of the simulator. Behind its ";" stands a comment.
            if *command && !starred && !named {
                if line.split_once(';').is_some_and(|(_, t)| is_alike(t.trim(), false, &names)) {
                    out.push(not_checked(line.to_string(), ALIKE.into()));
                }
                continue;
            }
            let (compared, ranged, measured) = claims(if named { rest } else { body });
            if is_alike(line, under, &names) {
                out.push(not_checked(line.to_string(), ALIKE.into()));
            } else if named && starred && rest.trim_matches([':', '.', ' ', '*', '-']).is_empty() {
                headings.push(not_checked(line.to_string(), HEADING.into()));
            }
            // A line with its own number is no heading.
            under |= named && !(compared || ranged || measured);
        }
    }
    // Over limits that were read, or that are said, a heading leaves nothing out.
    if read == 0 && out.is_empty() { headings } else { out }
}

/// [`alike`] beside `others` limits that were read elsewhere, as from the file beside the drawing: a heading alone leaves
/// nothing out then.
pub fn unsaid(s: &Sheet, others: usize) -> Vec<Verdict> {
    let mut v = alike(s);
    v.retain(|v| others == 0 || v.answer.why() != HEADING);
    v
}

/// The names of the `.meas` lines on the sheet, in small letters.
fn meas_names(s: &Sheet) -> Vec<String> {
    let lines = s.items.iter().filter_map(|i| if let Item::Text { text, command: true, .. } = i { Some(text.to_lowercase()) } else { None });
    lines.flat_map(|t| t.lines().filter_map(|l| {
        let mut w = l.split_whitespace();
        w.next().filter(|w| [".meas", ".measure"].contains(w))?;
        w.find(|w| !["tran", "ac", "dc", "op", "noise", "tf"].contains(w)).map(String::from)
    }).collect::<Vec<_>>()).collect()
}

/// Whether a line of a comment looks like a limit. `under` says that a line above it was a heading over limits.
fn is_alike(line: &str, under: bool, names: &[String]) -> bool {
    let body = line.trim_start_matches(|c: char| c.is_whitespace() || "*;.".contains(c));
    let (word, rest) = body.split_at(body.find(|c: char| c.is_whitespace() || ":=.,".contains(c)).unwrap_or(body.len()));
    let word = word.to_lowercase();
    // `* note` where `* limit` could stand: the person took the limit out. "Note: V(out) max <= 3.6 V" is a requirement.
    if body.starts_with("note") && word == "note" && line.starts_with('*') && rest.starts_with(char::is_whitespace) {
        return false;
    }
    let named = nearly_limit(&word);
    let (compared, ranged, measured) = claims(if named { rest } else { body });
    let any = compared || ranged || measured;
    let written = if named { rest } else { body };
    let written = written.trim_start_matches(|c: char| c.is_whitespace() || ":=.,".contains(c));
    let says = written.to_lowercase();
    // "t63 at most 0.5 ms", "V(out) under 3.6 V": it begins with what the simulator works out, and has a number behind it.
    let first = says.split(|c: char| c.is_whitespace() || "<>≤≥:=,".contains(c)).next().unwrap_or_default();
    let digit = |t: &str| t.contains(|c: char| c.is_ascii_digit());
    let about = (names.iter().any(|n| n == first) || first.starts_with("v(") || first.starts_with("i(")) && digit(&says[first.len()..]);
    // "* limit" alone or with a sign behind it, as in "* limit: output under 0.5 V", is the word of a limit in any other words.
    let ours = line.strip_prefix('*').map(str::trim_start).and_then(|t| t.get(..5).zip(t.get(5..))).is_some_and(|(w, t)| w.eq_ignore_ascii_case("limit") && t.starts_with(|c: char| c.is_whitespace() || ":=,".contains(c)));
    if named {
        // "Limit to < 30 V" is a sentence, and no channel is called "to".
        return about || ours && digit(&says) || any && first != "to" && (line.starts_with('*') || limits(written).is_ok() || short(&says));
    }
    under && (any || about) || (compared || measured) && [line, body].iter().any(|t| limits(t).is_ok())
}

/// "vout < 3.6 v" and "vout max 3.6 v" name one thing in front of the number. "the input to < 30 v" is a sentence.
fn short(says: &str) -> bool {
    let measurements = known().iter().flat_map(|k| std::iter::once(k.name).chain(k.also.iter().copied())).flat_map(|n| n.split_whitespace().map(str::to_lowercase).collect::<Vec<_>>()).collect::<Vec<_>>();
    let head = says.split(['<', '>', '≤', '≥']).next().unwrap_or_default();
    let words: Vec<&str> = head.split_whitespace().take_while(|w| !w.starts_with(|c: char| c.is_ascii_digit())).filter(|w| w.contains(char::is_alphanumeric) && !measurements.iter().any(|m| m == w)).collect();
    words.len() < 2 && words != ["to"]
}

/// "limit" or "limits", with at most one letter more, less or other, or two letters that changed places.
fn nearly_limit(word: &str) -> bool {
    let w: Vec<char> = word.chars().collect();
    ["limit", "limits"].iter().any(|l| {
        let l: Vec<char> = l.chars().collect();
        let without = |long: &[char], short: &[char]| (0..long.len()).any(|i| long[..i] == short[..i] && long[i + 1..] == short[i..]);
        let off: Vec<usize> = (0..w.len().min(l.len())).filter(|i| w[*i] != l[*i]).collect();
        match (w.len(), l.len()) {
            (a, b) if a == b => off.len() < 2 || matches!(off[..], [i, j] if j == i + 1 && w[i] == l[j] && w[j] == l[i]),
            (a, b) if a == b + 1 => without(&w, &l),
            (a, b) if a + 1 == b => without(&l, &w),
            _ => false,
        }
    })
}

/// What makes a line more than prose: a comparison with a number, a range of numbers, and a measurement with a number behind it.
fn claims(text: &str) -> (bool, bool, bool) {
    let low = text.to_lowercase();
    let number = |t: &str| t.trim_start_matches(|c: char| c.is_whitespace() || "+-−.=".contains(c)).starts_with(|c: char| c.is_ascii_digit());
    // An arrow, "->", compares nothing.
    let compared = low.match_indices(['<', '>', '≤', '≥']).any(|(i, s)| !low[..i].ends_with('-') && number(&low[i + s.len()..]));
    let ranged = low.match_indices("..").any(|(i, _)| low[..i].split_whitespace().last().is_some_and(|w| w.contains(|c: char| c.is_ascii_digit())) && number(&low[i + 2..]));
    // "Vin is 9..15 V" is what a person writes beside a connector.
    let measured = known().iter().flat_map(|k| std::iter::once(k.name).chain(k.also.iter().copied())).filter(|n| !["is", "equals"].contains(n)).any(|n| {
        let n = n.to_lowercase();
        low.match_indices(n.as_str()).any(|(i, _)| low[..i].chars().next_back().is_none_or(char::is_whitespace) && low[i + n.len()..].starts_with(char::is_whitespace) && number(&low[i + n.len()..]))
    });
    (compared, ranged, measured)
}

/// The words of a drawing's limits that cannot be read, for a person: one line each.
pub fn unread_words(bad: &[(String, String)]) -> String {
    bad.iter().map(|(t, why)| format!("* limit {t}: {why}")).collect::<Vec<_>>().join("\n")
}

/// The first line of every answer, in the shared form: "1 of 3 checks failed. Failed: t63 value: 1.31 ms, limit ≤ 1.20 ms".
pub fn headline(v: &[Verdict], limits: usize) -> String {
    // A .meas is named by itself: "vtop: 4.97 V", not "vtop value: 4.97 V".
    let named: Vec<Verdict> = v.iter().cloned().map(|mut x| { if x.what == VALUE { x.what = String::new(); } x }).collect();
    quarter_report::Report { verdicts: named, limits, ..quarter_report::Report::default() }.headline()
}

/// The place of a `.meas` in the verdicts: its name, with its step when the drawing has steps.
pub fn meas_place(r: &crate::work::MeasRow) -> String {
    r.step.as_ref().map_or_else(|| r.m.name.clone(), |s| format!("{} [{s}]", r.m.name))
}

/// 0 for a failure, 1 not checked, 2 passed: what stands first.
pub fn rank(a: &Held) -> u8 {
    match a { Held::Crossed => 0, Held::NotChecked(_) => 1, Held::Held => 2 }
}

/// The worst verdict a `.meas` has, if a limit holds for it.
pub fn for_meas<'a>(v: &'a [Verdict], r: &crate::work::MeasRow) -> Option<&'a Verdict> {
    let place = meas_place(r);
    v.iter().filter(|x| x.what == VALUE && x.place.first() == Some(&place)).min_by_key(|x| rank(&x.answer))
}

/// Everything a run says about limits, for a script: the first line, the exit code and each check.
pub fn json(v: &[Verdict], limits: usize, in_the_drawing: usize) -> serde_json::Value {
    let checks: Vec<serde_json::Value> = v.iter().map(|x| serde_json::json!({"of": x.place.join(" "), "what": x.what, "value": x.value, "found": x.found, "least": x.least, "most": x.most, "unit": x.unit, "verdict": x.answer.word(), "why": x.answer.why()})).collect();
    serde_json::json!({"headline": headline(v, limits), "exit_code": exit(v), "limits": limits, "limits_in_the_drawing": in_the_drawing, "checks": checks})
}

/// The same, with the limits file beside the drawing: its name, its SHA-256, how many limits it has and how many lines of it (or
/// the file itself) could not be read. Null when there is none, or when it is the file that was named.
pub fn json_with(v: &[Verdict], limits: usize, in_the_drawing: usize, beside: Option<&Beside>) -> serde_json::Value {
    let mut j = json(v, limits, in_the_drawing);
    j["limits_beside_the_drawing"] = beside.map_or(serde_json::Value::Null, |b| serde_json::json!({"file": b.name, "sha256": Some(&b.sha256).filter(|s| !s.is_empty()), "limits": b.limits.all.len(), "could_not_be_read": b.unread.len()}));
    j
}

/// The curves of a run: the one with an axis that was worked out last, as the window shows it.
fn curves(a: &Answer) -> Option<&Plot> {
    a.plots.iter().rev().find(|p| p.x.len() > 1)
}

fn rest(a: &Answer) -> Option<&Plot> {
    a.plots.iter().find(|p| p.title == "Operating point")
}

/// The unit a series is in, as limits write it.
fn unit_of(name: &str, unit: &str) -> String {
    if unit.is_empty() { if name.to_ascii_uppercase().starts_with('I') { "A".into() } else { "V".into() } } else { unit.to_string() }
}

fn verdict(place: String, l: &Limit, value: Option<f64>, answer: Held) -> Verdict {
    let found = value.map(|v| quarter_report::beside(v, &l.least.iter().chain(&l.most).copied().collect::<Vec<_>>(), &l.unit)).unwrap_or_default();
    Verdict { place: vec![place], what: l.what.to_string(), value, found, least: l.least, most: l.most, unit: l.unit.clone(), answer }
}

/// A simulator's numbers are exact to their rounding: only that close to a limit is too close to call. Where the
/// run itself doubts its digits, neither a pass nor a fail is made of them.
fn held(v: f64, l: &Limit, a: &Answer) -> Held {
    if a.rough.is_some() {
        return hold(v, a.slack(v), l.least, l.most, &a.slack_why());
    }
    hold(v, 1e-9 * v.abs().max(1e-15), l.least, l.most, "The value is within the rounding of the simulator of its limit.")
}

/// The same for a value that has a doubt of its own.
fn held_within(v: f64, doubt: f64, l: &Limit, a: &Answer) -> Held {
    if doubt <= if a.rough.is_some() { a.slack(v) } else { 0. } {
        return held(v, l, a);
    }
    hold(v, doubt, l.least, l.most, &format!("The level that it is counted from is known to {}. A longer run settles further.", quarter_report::text(doubt, &l.unit)))
}

/// Holds every limit against the answer of a drawing. One verdict for each curve or step that a limit names.
pub fn check(a: &Answer, limits: &Limits) -> Vec<Verdict> {
    let mut out = vec![];
    for l in &limits.all {
        if !a.faults.is_empty() {
            out.push(verdict(l.of.clone(), l, None, Held::NotChecked(format!("The drawing was not worked out: {}", a.faults[0].text))));
            continue;
        }
        if l.what == VALUE {
            out.extend(value(a, l));
            continue;
        }
        let Some(what) = What::ALL.iter().copied().find(|w| w.name() == l.what) else {
            out.push(verdict(l.of.clone(), l, None, Held::NotChecked(format!("{} is not measured on a simulation.", l.what))));
            continue;
        };
        let Some(p) = curves(a) else {
            out.push(verdict(l.of.clone(), l, None, Held::NotChecked(format!("{} needs a curve: the drawing has no run in time, over frequency or as a sweep, only its rest. Use {} value for a value at rest.", l.what.to_lowercase(), l.of))));
            continue;
        };
        let from = out.len();
        on(a, l, what, p, &mut out);
        // The limit is held against the run that the window shows, the last. A size over frequency or a harmonic says nothing of
        // the volts in time: where another run of the drawing crosses the limit, nobody can say that it holds.
        for q in a.plots.iter().filter(|q| q.x.len() > 1 && q.title != p.title && matches!(q.title, "Transient" | "DC sweep")) {
            let mut there = vec![];
            on(a, l, what, q, &mut there);
            let Some(bad) = there.iter().find(|v| v.answer == Held::Crossed) else { continue };
            for v in out[from..].iter_mut().filter(|v| v.answer == Held::Held) {
                v.answer = Held::NotChecked(format!("The drawing has more than one run. This is of the {}, and in the {} {} is {}. Keep the run that the limit is meant for.", p.title, q.title, bad.place.join(" "), bad.found));
            }
        }
    }
    // The numbers are of a circuit without a value that the person gave: neither a pass nor a fail is made of them.
    if let Some(why) = &a.unused {
        for v in out.iter_mut().filter(|v| !matches!(v.answer, Held::NotChecked(_))) {
            v.answer = Held::NotChecked(format!("{why}. It could change the result."));
        }
    }
    out
}

/// What a curve has once for each edge or pulse.
struct Seen {
    /// Every value with its doubt.
    all: Vec<(f64, f64)>,
    noun: &'static str,
    /// Why nothing can pass here.
    open: Option<String>,
    /// How many times longer an edge may be that the end of the run cuts, and the words for it.
    cut: Option<(f64, String)>,
}

/// None of a rise: the curve has none. A time of a simulator is exact, and the level that an overshoot is counted from is as far off
/// as the curve still rings.
fn of_each(what: What, x: &[f64], y: &[f64], m: &crate::measure::Measured, l: &Limit) -> Result<Seen, String> {
    let levels = (m.settled.0.unwrap_or(m.min), m.settled.1.unwrap_or(m.max));
    let up = if what == What::Rise { rises(x, y, levels.0, levels.1) } else { vec![] };
    if what == What::Rise && up.is_empty() {
        return Ok(Seen { all: vec![], noun: "edges", open: None, cut: None });
    }
    let c = cycles::find(x, y, m, levels, 0., false, true);
    let many = cycles::gather(what, &c, &up, 0., l.most, true)?;
    let of_level = matches!(what, What::Overshoot | What::Undershoot);
    let cut = if matches!(what, What::Rise | What::Fall) { cycles::unsettled(&c, what == What::Rise) } else { None };
    Ok(Seen { all: many.all.iter().map(|e| (e.value, if of_level { e.doubt } else { 0. })).collect(), noun: many.noun, open: many.open, cut })
}

/// Holds one limit against the curves of one run.
fn on(a: &Answer, l: &Limit, what: What, p: &Plot, out: &mut Vec<Verdict>) {
    {
        // A curve of a .step run is named with its step, "V(out) [C=10n]": the limit holds for each step.
        // Each is measured on the points of its own run: a short pulse can fall between the shared points of the drawing.
        let named: Vec<(String, &Plot, &quarter_spice::Series)> = a.curves_of(p).into_iter().filter(|(n, ..)| fits(&l.of, n) || fits(&l.of, n.split(" [").next().unwrap_or(n))).collect();
        if named.is_empty() {
            out.push(verdict(l.of.clone(), l, None, Held::NotChecked(format!("{} is not in the {} of this drawing: no such net or part.", l.of, p.title))));
            return;
        }
        for (called, p, s) in named {
            // In an AC run a voltage is its size.
            let y: Vec<f64> = if s.imag.is_empty() { s.values.clone() } else { s.values.iter().zip(&s.imag).map(|(re, im)| re.hypot(*im)).collect() };
            let unit = what.unit(&unit_of(&s.name, s.unit)).to_string();
            if unit != l.unit {
                out.push(verdict(called.clone(), l, None, Held::NotChecked(format!("The limit is in {}, and the {} of {called} is in {unit}.", l.unit, l.what.to_lowercase()))));
                continue;
            }
            // A sweep of two sources has a curve for each value of the second one, one after the other: the limit holds for each.
            let curves = if p.curve > 1 { p.curve_names() } else { vec![] };
            let parts = if curves.is_empty() { vec![(called.clone(), 0..p.x.len())] } else { curves.iter().enumerate().map(|(k, c)| (format!("{called} [{c}]"), k * p.curve..(k + 1) * p.curve)).collect() };
            for (name, part) in parts {
                let (px, py) = (&p.x[part.clone()], y.get(part).unwrap_or_default());
                let m = measure(px, py, f64::NEG_INFINITY, f64::INFINITY);
                if let (true, Some(m)) = (matches!(what, What::Rise | What::Fall) || what.of_each(), &m) {
                    // Every edge and every pulse is held, as on the bench, and the worst of them is the answer.
                    let Seen { all, noun, open, cut } = match of_each(what, px, py, m, l) {
                        Ok(x) => x,
                        Err(why) => {
                            out.push(verdict(name, l, None, Held::NotChecked(why)));
                            continue;
                        }
                    };
                    let high_first = |t: f64| if l.most.is_some() { -t } else { t };
                    let worst = all.iter().map(|(t, doubt)| (*t, held_within(*t, *doubt, l, a))).min_by(|a, b| rank(&a.1).cmp(&rank(&b.1)).then(high_first(a.0).total_cmp(&high_first(b.0))));
                    if let Some((t, answer)) = worst {
                        // An edge that the end of the run cuts is not shorter than what was read of it.
                        let cut = cut.filter(|(longer, _)| match &answer {
                            Held::Held => l.most.is_some_and(|x| longer * t > x),
                            Held::Crossed => l.least.is_some_and(|x| t < x && longer * t >= x),
                            Held::NotChecked(_) => false,
                        }).map(|c| c.1);
                        // One that is beyond the limit was seen, and what was not seen does not change that. Only how far a curve
                        // goes past its level can read too low.
                        let sure = cut.is_none() && answer == Held::Crossed && (!matches!(what, What::Overshoot | What::Undershoot) || l.most.is_some_and(|x| t > x));
                        let answer = cut.or(open).filter(|_| !sure).map_or(answer, Held::NotChecked);
                        let mut v = verdict(name, l, Some(t), answer);
                        if all.len() > 1 {
                            let (high, low) = if matches!(what, What::Rise | What::Fall) { ("slowest of", "fastest of") } else { ("highest of", "lowest of") };
                            let place = if all.iter().all(|e| (e.0 - t).abs() <= 1e-3 * t.abs()) { "all" } else if all.iter().all(|e| e.0 <= t) { high } else if all.iter().all(|e| e.0 >= t) { low } else { "one of" };
                            v.found += &format!(", {place} {} {noun}", all.len());
                        }
                        out.push(v);
                        continue;
                    }
                }
                let window = m.as_ref().filter(|_| matches!(what, What::Mean | What::Rms)).and_then(|m| m.window(p.axis_unit));
                let v = m.and_then(|m| if what == What::Rise { m.rise } else { what.value(&m) });
                match v {
                    Some(v) => {
                        let mut v = verdict(name, l, Some(v), held(v, l, a));
                        // The mean of a cycle leaves out a first pulse that is no part of one: the answer says which part it is of.
                        v.found += &window.map_or(String::new(), |w| format!(", {w}"));
                        out.push(v);
                    }
                    None => {
                        let why = format!("{name} has no {}: {}", l.what.to_lowercase(), if what == What::Rise || what == What::Fall || what.of_each() { "it never goes from one level to another" } else { "it does not repeat" });
                        out.push(verdict(name, l, None, Held::NotChecked(why)));
                    }
                }
            }
        }
    }
}

/// The unit of a `.meas`. The simulator gives one for a curve by itself. For `MAX V(out)*I(R1)` it is that of the formula, and for
/// a PARAM, such as `t2-t1`, it comes from those in it. Empty when it is not known.
fn unit_of_meas(a: &Answer, m: &meas::Measured, deep: usize) -> &'static str {
    if !m.unit.is_empty() {
        return m.unit;
    }
    let Some(line) = meas::read(&a.netlist).0.into_iter().find(|x| x.name.eq_ignore_ascii_case(&m.name)) else { return "" };
    match &line.kind {
        // The area under a power is an energy, and under a current a charge.
        meas::Kind::Stat(meas::Stat::Integ, e, ..) if m_over_time(a, line.on) => match unit_of_formula(a, e) {
            "W" => "J",
            "A" => "C",
            _ => "",
        },
        meas::Kind::Stat(meas::Stat::Integ, ..) => "",
        meas::Kind::Stat(_, e, ..) | meas::Kind::FindAt(e, _) | meas::Kind::FindWhen(e, _) => unit_of_formula(a, e),
        meas::Kind::Param(e) => unit_of_param(a, e, deep),
        _ => "",
    }
}

/// Whether a `.meas` reads a run in time.
fn m_over_time(a: &Answer, on: Option<&str>) -> bool {
    match on {
        Some(t) => t == "Transient",
        None => curves(a).is_some_and(|p| p.title == "Transient"),
    }
}

/// The unit of a formula of curves, such as W for `V(out)*I(R1)`.
fn unit_of_formula(a: &Answer, e: &str) -> &'static str {
    for p in a.plots.iter().filter(|p| !p.x.is_empty()) {
        // A curve of a .step run has its step behind its name.
        let get = |n: &str| p.series.iter().find(|s| s.name.split(" [").next().is_some_and(|b| b.eq_ignore_ascii_case(n)));
        if let Ok(s) = meas::trace(e, &p.x[..1], p.title == "Transient", &get) {
            return s.unit;
        }
    }
    ""
}

/// The unit of a PARAM. Each `.meas` in it stands as a voltage of its name with its own unit, so that `t2-t1` and `t63*1` are in
/// seconds, and `v/i` in ohms, by the rules of a curve.
fn unit_of_param(a: &Answer, e: &str, deep: usize) -> &'static str {
    let (mut text, mut word) = (String::new(), String::new());
    let mut known: Vec<quarter_spice::Series> = vec![];
    for c in e.chars().chain([' ']) {
        // "1e-3" ends at its sign here: 1e is no name, so it is left as it is.
        if c.is_alphanumeric() || matches!(c, '_' | '.') {
            word.push(c);
            continue;
        }
        match a.meas.iter().find(|r| r.m.value.is_some() && r.m.name.eq_ignore_ascii_case(&word)) {
            Some(r) => {
                let unit = if deep < 8 { unit_of_meas(a, &r.m, deep + 1) } else { "" };
                // One without a unit is no plain number: a charge would pass as one.
                if unit.is_empty() {
                    return "";
                }
                let name = format!("V({word})");
                known.push(quarter_spice::Series { name: name.clone(), unit, values: vec![1.], imag: vec![], inner: false });
                text += &name;
            }
            None => text += &word,
        }
        word.clear();
        text.push(c);
    }
    let get = |n: &str| known.iter().find(|s| s.name.eq_ignore_ascii_case(n));
    meas::trace(text.trim(), &[1.], false, &get).map_or("", |s| s.unit)
}

/// A `.meas` by its name, one verdict for each step, else a value at rest such as V(out).
fn value(a: &Answer, l: &Limit) -> Vec<Verdict> {
    let rows: Vec<&crate::work::MeasRow> = a.meas.iter().filter(|r| r.m.name.eq_ignore_ascii_case(&l.of)).collect();
    if !rows.is_empty() {
        return rows.iter().map(|r| {
            let place = meas_place(r);
            let unit = unit_of_meas(a, &r.m, 0);
            match r.m.value {
                // A .meas has the unit of what it measured; a limit in another unit is not checked, and one without a unit is in none.
                Some(v) if unit == l.unit => verdict(place, l, Some(v), held(v, l, a)),
                Some(_) if unit.is_empty() => verdict(place, l, None, Held::NotChecked(format!("The limit is in {}, and the unit of {} is not known: it is worked out from others, or by an integral. Measure a curve, such as MAX V(out).", l.unit, r.m.name))),
                Some(_) => verdict(place, l, None, Held::NotChecked(format!("The limit is in {}, and {} is in {unit}.", l.unit, r.m.name))),
                None => verdict(place, l, None, Held::NotChecked(format!("{}: {}", r.m.name, r.m.why.clone().unwrap_or_else(|| "not found".into())))),
            }
        }).collect();
    }
    // With steps the point of rest is that of the first run only, and a limit holds for every run.
    let stepped = a.plots.iter().find(|p| p.title == "Steps at rest").and_then(|p| Some((p, p.series.iter().find(|s| fits(&l.of, &s.name))?)));
    if let Some((p, s)) = stepped {
        let unit = unit_of(&s.name, s.unit);
        let curves = p.x.len() > p.curve && p.curve > 0;
        return s.values.iter().zip(&p.x).enumerate().map(|(i, (v, x))| {
            let step = step::label(&[(step::What::Param(p.axis.clone()), *x)]);
            let place = if curves { format!("{} [{step}, curve {}]", s.name, i / p.curve + 1) } else { format!("{} [{step}]", s.name) };
            if unit != l.unit {
                verdict(place, l, None, Held::NotChecked(format!("The limit is in {}, and {} is in {unit}.", l.unit, s.name)))
            } else if !v.is_finite() {
                verdict(place, l, None, Held::NotChecked(format!("{} has no value in this step.", s.name)))
            } else {
                verdict(place, l, Some(*v), held(*v, l, a))
            }
        }).collect();
    }
    let at_rest = rest(a).and_then(|p| p.series.iter().find(|s| fits(&l.of, &s.name)));
    match at_rest {
        Some(s) => {
            let v = s.values.first().copied().unwrap_or(f64::NAN);
            let unit = unit_of(&s.name, s.unit);
            if unit != l.unit {
                return vec![verdict(s.name.clone(), l, None, Held::NotChecked(format!("The limit is in {}, and {} is in {unit}.", l.unit, s.name)))];
            }
            vec![verdict(s.name.clone(), l, Some(v), held(v, l, a))]
        }
        None => vec![verdict(l.of.clone(), l, None, Held::NotChecked(format!("{} is no .meas of this drawing, and no net or part at rest.", l.of)))],
    }
}

/// 0 all passed, 3 one failed, 5 something not checked or no limit at all.
pub fn exit(v: &[Verdict]) -> i32 {
    if v.iter().any(|v| v.answer == Held::Crossed) {
        3
    } else if v.is_empty() || v.iter().any(|v| matches!(v.answer, Held::NotChecked(_))) {
        5
    } else {
        0
    }
}

/// The verdicts as lines for a terminal, the worst first.
pub fn words(v: &[Verdict]) -> String {
    let mut sorted: Vec<&Verdict> = v.iter().collect();
    sorted.sort_by_key(|v| rank(&v.answer));
    let mut out = String::new();
    for x in sorted {
        let why = x.answer.why();
        out += &format!("{:<12} {} {}  {}  {}{}\n", x.answer.word(), x.place.join(" "), x.what.to_lowercase(), if x.found.is_empty() { "-" } else { x.found.as_str() }, x.range(), if why.is_empty() { String::new() } else { format!("  ({why})") });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::work::work;
    use std::sync::atomic::AtomicBool;

    /// The RC charge example, with its own command, and the lines given added.
    fn rc(lines: &[&str]) -> Answer {
        let mut s: Sheet = crate::samples::SAMPLES.iter().find(|x| x.id == "rc").unwrap().sheet();
        for (k, l) in lines.iter().enumerate() {
            s.items.push(Item::Text { at: (96, 500 + 32 * k as i32), text: l.to_string(), command: true, look: "Left 2".into() });
        }
        work(&s, "t", None, &AtomicBool::new(false))
    }

    #[test]
    fn a_limit_on_a_curve_passes_fails_and_names_what_is_missing() {
        let a = rc(&[]);
        let top = curves(&a).and_then(|p| p.get("V(out)")).map(|s| s.values.iter().copied().fold(f64::NEG_INFINITY, f64::max)).unwrap();
        let l = limits(&format!("V(out) max <= {} V\nV(out) max <= {} V\nV(nowhere) max <= 1 V\nV(out) rise time <= 1 V", top * 1.1, top * 0.9)).unwrap_err();
        assert!(l.contains("line 4"), "a rise time in volts is refused with its line: {l}");
        let l = limits(&format!("V(out) max <= {} V\nV(out) max <= {} V\nV(nowhere) max <= 1 V", top * 1.1, top * 0.9)).unwrap();
        let v = check(&a, &l);
        assert_eq!(v.iter().map(|v| v.answer.word()).collect::<Vec<_>>(), ["PASS", "FAIL", "Not checked"], "{v:#?}");
        assert!(v[2].answer.why().contains("V(nowhere)"));
        assert_eq!(exit(&v), 3);
        assert_eq!(exit(&v[..1]), 0);
        assert_eq!(exit(&v[2..3]), 5, "a missing net is not checked, never a pass");
        assert!(words(&v).starts_with("FAIL"));
    }

    #[test]
    fn a_meas_is_held_by_its_name_and_a_missing_one_is_not_checked() {
        let a = rc(&[".meas tran top MAX V(out)", ".meas tran never WHEN V(out)=1000"]);
        let top = a.meas.iter().find(|r| r.m.name == "top").and_then(|r| r.m.value).unwrap();
        let l = limits(&format!("top value {}..{} V\nnever value <= 1 s\ngone value <= 1 V\ntop value <= 1 s", top * 0.99, top * 1.01)).unwrap();
        let v = check(&a, &l);
        assert_eq!(v.iter().map(|v| v.answer.word()).collect::<Vec<_>>(), ["PASS", "Not checked", "Not checked", "Not checked"], "{v:#?}");
        assert!(v[1].answer.why().contains("not found"));
        assert!(v[2].answer.why().contains("no .meas"));
        assert!(v[3].answer.why().contains("is in V"), "a limit in seconds on a voltage: {}", v[3].answer.why());
    }

    /// 5 V into 1 kOhm and 1 uF: the output goes from 0 to under 5 V, and V(out) x I(R1) is at most 2.5 V x 2.5 mA = 6.25 mW.
    /// Its square is under 100 of anything, and passed in volts, seconds and watts alike. Half of it stays in volts.
    #[test]
    fn a_meas_without_a_unit_is_held_in_no_unit() {
        let a = rc(&[".meas tran top MAX V(out)", ".meas tran low MIN V(out)", ".meas tran span PARAM top-low", ".meas tran square PARAM top*top", ".meas tran half PARAM top/2", ".meas tran p MAX V(out)*I(R1)", ".meas tran q INTEG I(R1)"]);
        assert!(a.meas.iter().all(|r| r.m.value.is_some()), "{:?}", a.meas);
        let v = check(&a, &limits("square value <= 100 V\nsquare value <= 100 s\nq value <= 1 V\nspan value <= 6 V\nspan value <= 6 s\np value <= 10 mW\np value <= 1 V\nhalf value <= 3 V\nhalf value <= 3 s").unwrap());
        assert_eq!(v.iter().map(|v| v.answer.word()).collect::<Vec<_>>(), ["Not checked", "Not checked", "Not checked", "PASS", "Not checked", "PASS", "Not checked", "PASS", "Not checked"], "{v:#?}");
        assert!(v[0].answer.why().contains("the unit of square is not known"), "{}", v[0].answer.why());
        assert!(v[4].answer.why().contains("span is in V") && v[6].answer.why().contains("p is in W"), "{v:#?}");
    }

    #[test]
    fn a_half_written_line_keeps_the_others_and_says_its_number() {
        let (l, bad) = read_lines("# Filter\nV(out) max <= 3.6 V\n\nV(out) max <=\nt63 value 0.9..1.1 ms\n");
        assert_eq!((l.title.as_str(), l.all.len()), ("Filter", 2));
        assert_eq!(bad.len(), 1);
        assert_eq!(bad[0], (4, "the limit has no number yet".to_string()), "{bad:?}");
        assert_eq!(beside(std::path::Path::new("/d/filter.asc")), std::path::PathBuf::from("/d/filter.limits.txt"));
    }

    /// On Unix "//folder/file" is the plain file beside the drawing, so the answer shows whether the link was followed.
    #[test]
    #[cfg(unix)]
    fn a_limits_file_that_is_a_link_to_a_different_computer_is_not_followed() {
        let d = std::env::temp_dir().join(format!("voltage-beside-link-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("real.txt"), "V(out) max <= 6 V\n").unwrap();
        let whole = d.canonicalize().unwrap().join("real.txt").display().to_string();
        let ask = |to: &str| {
            let _ = std::fs::remove_file(d.join("f.limits.txt"));
            std::os::unix::fs::symlink(to, d.join("f.limits.txt")).unwrap();
            let b = read_beside(&d.join("f.asc")).unwrap();
            (b.limits.all.len(), b.unread.len())
        };
        assert_eq!((ask("real.txt"), ask(&whole)), ((1, 0), (1, 0)), "ordinary links are followed");
        assert_eq!(ask(&format!("/{whole}")), (0, 1));
        let _ = std::fs::remove_dir_all(&d);
    }

    /// The file beside a drawing: lines that can be read are limits, every other one is Not checked, and so is a whole file that
    /// cannot be read. None of these passes.
    #[test]
    fn a_limits_file_beside_a_drawing_never_loses_a_line() {
        let b = Beside::new("f.limits.txt", Ok(b"\xef\xbb\xbf# Filter\r\nV(out) max <= 6 V\r\nV(out) max <=\r\n".to_vec()));
        assert_eq!((b.limits.title.as_str(), b.limits.all.len(), b.unread.len()), ("Filter", 1, 1), "{b:?}");
        assert_eq!(b.unread[0].place, ["f.limits.txt line 3"]);
        assert_eq!(exit(&b.unread), 5);
        assert_eq!(b.says(None), "Limits file beside the drawing: f.limits.txt, 1 limit. 1 of its lines could not be read.");
        for (read, why) in [(Err("permission denied".to_string()), "permission denied"), (Ok(vec![0xff, 0xfe, b'V', 0]), "not a UTF-8 text file")] {
            let b = Beside::new("f.limits.txt", read);
            assert!(b.limits.all.is_empty() && b.unread.len() == 1 && b.unread[0].answer.why().contains(why), "{b:?}");
            assert_eq!(exit(&b.unread), 5);
            assert_eq!(b.says(None), "The limits in f.limits.txt, beside the drawing, could not be read and were not checked.");
        }
        // Only a title: no limit, and no mistake.
        let b = Beside::new("f.limits.txt", Ok(b"# Filter\n\n".to_vec()));
        assert!(b.limits.all.is_empty() && b.unread.is_empty(), "{b:?}");
    }

    #[test]
    fn a_limits_file_that_was_named_counts_once_and_a_different_one_beside_it_counts_too() {
        let text = "V(out) max <= 6 V\n";
        let (own, sum) = (Beside::new("f.limits.txt", Ok(text.into())), quarter_report::sha256(text.as_bytes()));
        let mut l = limits(text).unwrap();
        assert_eq!((together(&mut l, Some(own.clone()), Some(&sum)), l.all.len()), (None, 1), "the same limits twice");
        let mut l = limits("V(in) max <= 6 V").unwrap();
        let b = together(&mut l, Some(own), Some("0")).unwrap();
        assert_eq!(l.all.iter().map(|l| l.of.as_str()).collect::<Vec<_>>(), ["V(in)", "V(out)"]);
        assert!(b.says(Some("l.txt")).ends_with("1 limit. Its limits were checked together with those in l.txt."), "{}", b.says(Some("l.txt")));
        // One that could not be opened has no sum, and is never taken for the file that was named.
        assert!(together(&mut l, Some(Beside::new("f.limits.txt", Err("no".into()))), Some("")).is_some());
    }

    #[test]
    fn a_limit_holds_for_every_step() {
        let a = rc(&[".param R1v=1k", ".step param R1v list 1k 2k"]);
        let l = limits("V(out) max <= 1000 V").unwrap();
        let v = check(&a, &l);
        // The RC example's R1 is not stepped by R1v, but each run is named and held.
        assert_eq!(v.len(), curves(&a).unwrap().series.iter().filter(|s| s.name.starts_with("V(out) [")).count());
        assert!(v.len() == 2 && v.iter().all(|v| v.answer == Held::Held), "{v:#?}");
    }

    /// A value that was given and not used could change the result, in one run and with steps. A footprint could not.
    #[test]
    fn a_limit_on_a_run_that_leaves_a_value_out_is_not_checked() {
        let word = |part: &str, step: &[&str]| {
            let a = rc(&[&["V9 p 0 5", part, ".param k=1", ".meas tran top MAX V(p)"][..], step].concat());
            assert!(a.faults.is_empty(), "{:?}", a.faults);
            let v = check(&a, &limits("V(p) max <= 6 V\nV(p) max <= 4 V\nV(p) value <= 6 V\ntop value <= 6 V").unwrap());
            (v.iter().map(|v| v.answer.word()).collect::<Vec<_>>(), a)
        };
        let fine = ["PASS", "FAIL", "PASS", "PASS"];
        for part in ["C9 p 0 1u Lser=1n", "C9 p 0 1u IC=2", "C9 p 0 1u strange", "D9 0 p DX\n.model DX D(Is=1n Foo=3)"] {
            let (got, a) = word(part, &[]);
            assert_eq!(got, ["Not checked"; 4], "{part}: {:?}", a.doubts);
            assert!(word(part, &[".step param k list 1 2"]).0.iter().all(|w| *w == "Not checked"), "{part}");
        }
        for part in ["C9 p 0 1u", "C9 p 0 1u footprint=C_0603", "C9 p 0 1u X7R", "C9 p 0 1u tol=5 V=16"] {
            let (got, a) = word(part, &[]);
            assert_eq!(got, fine, "{part}: {:?}", a.doubts);
        }
        assert!(word("C9 p 0 1u footprint=C_0603", &[]).1.doubts.iter().any(|d| d.text.contains("footprint")), "it stays a note");
    }

    /// A sine of 5 V with an AC size of 1: over frequency V(p) is 1 V, and `max <= 3 V` passed on that.
    #[test]
    fn a_limit_that_only_the_last_of_two_runs_holds_is_not_checked() {
        let a = rc(&["V9 p 0 SINE(0 5 1k) AC 1", "R9 p 0 1k", ".ac dec 10 10 1k"]);
        assert!(a.faults.is_empty(), "{:?}", a.faults);
        assert_eq!(curves(&a).unwrap().title, "AC");
        let v = check(&a, &limits("V(p) max <= 3 V\nV(p) max <= 6 V\nV(p) max <= 0.5 V").unwrap());
        assert_eq!(v.iter().map(|v| v.answer.word()).collect::<Vec<_>>(), ["Not checked", "PASS", "FAIL"], "{v:#?}");
        assert!(v[0].answer.why().contains("Transient") && v[0].answer.why().contains("more than one run"), "{}", v[0].answer.why());
    }

    /// 5 V for 100 ns in a run of 10 ms, with edges of 10 ns. On shared points of 21 us it read 0 V, and passed.
    #[test]
    fn a_short_pulse_fails_its_limit_in_every_step() {
        let a = rc(&["V9 p 0 PULSE(0 5 1m 10n 10n 100n 10m)", "R9 p q {R9v}", "C9 q 0 1n", ".param R9v=1k", ".step param R9v list 1k 2k", ".tran 10m"]);
        assert!(a.faults.is_empty(), "{:?}", a.faults);
        let v = check(&a, &limits("V(p) max <= 3 V").unwrap());
        assert_eq!(v.iter().map(|v| (v.place[0].as_str(), v.answer.word())).collect::<Vec<_>>(), [("V(p) [R9v=1k]", "FAIL"), ("V(p) [R9v=2k]", "FAIL")], "{v:#?}");
        assert!(v.iter().all(|v| (v.value.unwrap() - 5.).abs() < 1e-6), "{v:#?}");
        // From 10 to 90 % of a straight edge of 10 ns: 8 ns.
        let v = check(&a, &limits("V(p) rise time <= 9 ns").unwrap());
        assert!(v.len() == 2 && v.iter().all(|v| v.answer == Held::Held && (v.value.unwrap() - 8e-9).abs() < 1e-10), "{v:#?}");
    }

    /// The same pulse in 0.4 s beside a sine of 1 kHz, 16000 points in each run. Together that is more than the runs share, so
    /// on the shared points, 20 us apart, it is gone. The limit, the curve by its name and the words for an agent have it.
    #[test]
    fn a_short_pulse_is_seen_in_runs_too_long_to_share_their_points() {
        let a = rc(&["V9 p 0 PULSE(0 5 1m 10n 10n 100n 1)", "R9 p q {R9v}", "C9 q 0 1n", "V8 s 0 SINE(0 1 1k)", "R8 s 0 1k", ".param R9v=1k", ".step param R9v list 1k 2k", ".tran 0.4"]);
        assert!(a.faults.is_empty(), "{:?}", a.faults);
        let p = curves(&a).unwrap();
        assert!(a.runs.len() == 2 && a.runs.iter().map(|r| r.1.x.len()).sum::<usize>() > 20_000, "the case is no longer what it says");
        let v = check(&a, &limits("V(p) max <= 3 V").unwrap());
        assert!(v.len() == 2 && v.iter().all(|v| v.answer == Held::Crossed && (v.value.unwrap() - 5.).abs() < 1e-6), "{v:#?}");
        for name in ["V(p) [R9v=1k]", "v(P) [R9v=2k]"] {
            let (own, s) = a.curve(p, name).unwrap();
            assert_eq!(own.x.len(), s.values.len());
            assert!((s.values.iter().copied().fold(0., f64::max) - 5.).abs() < 1e-6, "{name}");
        }
        assert!(a.curve(p, "V(nowhere)").is_none());
        let words = crate::ask::context(&Sheet::default(), "t", &a, &crate::lab::Table::default());
        assert!(words.lines().any(|l| l.contains("V(p) [R9v=1k]:") && l.contains("highest 5")), "{words}");
    }

    /// Two straight edges of 5 V, in 1 us and in 10 us: from 10 to 90 % they take 0.8 us and 8 us. Only the first was held.
    #[test]
    fn a_slow_edge_after_a_fast_one_fails_the_rise_time() {
        let a = rc(&["V9 p 0 PWL(0 0 10u 0 11u 5 50u 5 51u 0 100u 0 110u 5 160u 5)", "R9 p 0 1k", ".tran 160u"]);
        assert!(a.faults.is_empty(), "{:?}", a.faults);
        let v = check(&a, &limits("V(p) rise time <= 5 us\nV(p) rise time >= 1 us\nV(p) rise time <= 9 us").unwrap());
        assert_eq!(v.iter().map(|v| v.answer.word()).collect::<Vec<_>>(), ["FAIL", "FAIL", "PASS"], "{v:#?}");
        for (v, want) in v.iter().zip([8e-6, 0.8e-6, 8e-6]) {
            assert!((v.value.unwrap() - want).abs() < 1e-9, "{v:#?}");
        }
        assert!(v[0].found.ends_with("slowest of 2 edges") && v[1].found.ends_with("fastest of 2 edges"), "{v:#?}");
    }

    /// The first pulse goes up in 1 us, 0.8 us from 10 to 90 %. The second one gets to 3 V of 5 V and falls back: the slowest edge
    /// has no time. One that is too fast has failed all the same.
    #[test]
    fn an_edge_that_stalls_does_not_pass_the_rise_time() {
        let run = |second: &str| {
            let a = rc(&[&format!("V9 p 0 PWL(0 0 10u 0 11u 5 50u 5 51u 0 100u 0 {second})"), "R9 p 0 1k", ".tran 160u"]);
            assert!(a.faults.is_empty(), "{:?}", a.faults);
            check(&a, &limits("V(p) rise time <= 5 us\nV(p) rise time >= 1 us\nV(p) overshoot <= 10 %").unwrap())
        };
        let v = run("110u 3 120u 0 160u 0");
        assert_eq!(v.iter().map(|v| v.answer.word()).collect::<Vec<_>>(), ["Not checked", "FAIL", "Not checked"], "{v:#?}");
        assert!(v[0].answer.why().contains("(a runt)"), "{v:#?}");
        let v = run("101u 5 140u 5 141u 0 160u 0");
        assert_eq!(v.iter().map(|v| v.answer.word()).collect::<Vec<_>>(), ["PASS", "FAIL", "PASS"], "{v:#?}");
    }

    /// 8 V for half a millisecond, then 5 V for half of each. The edges down go through 2.5 V at 0.5007, 1.5005 and 2.5005 ms, so the mean and
    /// the RMS are of two periods, 2.5 V and 5/√2 = 3.54 V, and the 8 V are in neither (4.36 V RMS over all). It says so.
    #[test]
    fn a_mean_of_whole_periods_names_its_window() {
        let a = rc(&["V9 p 0 PWL(0 8 0.5m 8 0.501m 0 1m 0 1.001m 5 1.5m 5 1.501m 0 2m 0 2.001m 5 2.5m 5 2.501m 0 3m 0)", "R9 p 0 1k", ".tran 3m"]);
        assert!(a.faults.is_empty(), "{:?}", a.faults);
        let v = check(&a, &limits("V(p) rms <= 4 V\nV(p) mean <= 3 V\nV(p) max <= 9 V").unwrap());
        assert!((v[0].value.unwrap() - 3.5355).abs() < 0.01 && (v[1].value.unwrap() - 2.5).abs() < 0.01, "{v:#?}");
        for v in &v[..2] {
            assert!(v.found.contains("over 2 whole periods from 50") && v.found.ends_with("µs"), "{v:#?}");
        }
        assert!(!v[2].found.contains("period"), "{v:#?}");
    }

    #[test]
    fn a_list_of_temperatures_is_held_at_each_of_them() {
        // A current of 1 mA into 1k (1 + 0.01 (T - 27)): 0.98 V at 25 and 1.58 V at 85 degrees. Only 25 was run.
        let a = rc(&["I9 0 hot 1m", "R9 hot 0 1k tc1=0.01", ".temp 25 85"]);
        assert!(a.faults.is_empty(), "{:?}", a.faults);
        let v = check(&a, &limits("V(hot) value <= 1.2 V").unwrap());
        assert_eq!(v.iter().map(|v| (v.place[0].as_str(), v.answer.word())).collect::<Vec<_>>(), [("V(hot) [temp=25]", "PASS"), ("V(hot) [temp=85]", "FAIL")], "{v:#?}");
        assert!((v[1].value.unwrap() - 1.58).abs() < 1e-6, "{v:#?}");
        assert_eq!(exit(&v), 3);
    }

    /// The sample with limits in its drawing, worked out.
    fn sample() -> (Answer, Vec<Verdict>) {
        let s: Sheet = crate::samples::SAMPLES.iter().find(|x| x.id == "rc-limits").unwrap().sheet();
        let a = work(&s, "rc-limits", None, &AtomicBool::new(false));
        let (l, bad) = in_drawing(&a.netlist);
        assert!(bad.is_empty(), "{bad:?}");
        let v = check(&a, &Limits { title: String::new(), all: l });
        (a, v)
    }

    #[test]
    fn limits_are_read_from_comment_lines_of_the_drawing() {
        let (l, bad) = in_drawing("* a title\n* limit t63 value 0.9..1.1 ms\n*   LIMIT V(out) max <= 3.6 V\n* limits of the filter\n* limited by the fuse\n.tran 1m\nR1 a b 1k * limit r value <= 1 V\n");
        assert!(bad.is_empty(), "{bad:?}");
        assert_eq!(l.len(), 2);
        assert_eq!((l[0].of.as_str(), l[0].what), ("t63", VALUE));
        assert!((l[0].least.unwrap() - 0.9e-3).abs() < 1e-15 && (l[0].most.unwrap() - 1.1e-3).abs() < 1e-15, "{:?}", l[0]);
        assert_eq!((l[1].of.as_str(), l[1].most, l[1].least), ("V(out)", Some(3.6), None));
        // A line that cannot be read is named, with its reason, and never dropped.
        let (l, bad) = in_drawing("* limit vout 3.2..3.4\n* limit t63 value <= 1 ms\n* limit\n");
        assert_eq!((l.len(), bad.len()), (1, 2), "{bad:?}");
        assert_eq!(bad[0].0, "vout 3.2..3.4");
        assert!(unread_words(&bad).starts_with("* limit vout 3.2..3.4: "));
    }

    /// QA V3: a text that looks like a limit and is not read as one is said, and prose is prose.
    #[test]
    fn a_text_that_looks_like_a_limit_is_told_from_prose() {
        let of = |texts: &[&str]| {
            let mut s = Sheet::default();
            for (k, t) in texts.iter().enumerate() {
                s.items.push(Item::Text { at: (0, 32 * k as i32), text: t[1..].into(), command: t.starts_with('!'), look: "Left 2".into() });
            }
            alike(&s).iter().map(|v| v.place[0].clone()).collect::<Vec<_>>()
        };
        for one in [";* limit t63 value <= 0.5 ms", ";limit t63 value <= 0.5 ms", ";Limit: V(out) max 3.6 V", "!* limits t63 value <= 0.5 ms", "!* limt t63 value 0.9..1.1 ms", "!* lmiit t63 value <= 1 ms", "!** limit t63 value <= 1 ms", "!*limit: t63 value <= 1 ms", "!limit t63 value <= 1 ms", ";V(out) max <= 3.6 V", "!* t63 value 0.9..1.1 ms", "!* limits", "!* Limits:"] {
            assert_eq!(of(&[one]), [&one[1..]], "{one}");
        }
        assert_eq!(of(&["!* limits\n* the slowest corner <= 2 ms\n.tran 5m"]), ["* the slowest corner <= 2 ms"]);
        for prose in ["!* note t63 value 0.9..1.1 ms", "!* limit t63 value <= 1 ms", "!* limits of the filter", ";* limited by the fuse F1, 2 A", ";Limit switch S1, 24 V", ";The limits are in rc.limits.txt", ";Limits: see the specification, page 3", ";Limiter: -> 3 V", ";Vin is 9..15 V", ";RC charge\nR < 1k is too fast", "!.tran 5m", "!.step param r list 1k 2k", "!.meas tran t63 when V(out)=0.632", ";1..5 of 9", ";"] {
            assert!(of(&[prose]).is_empty(), "{prose}");
        }
        // In other words, and behind a directive: the whole line is said.
        for one in [";Note: V(out) max <= 3.6 V", "!* Note: V(out) max <= 3.6 V", "!* Note V(out) max <= 3.6 V", ";Remark: V(out) max <= 3.6 V", ";* limit t63 at most 0.5 ms", ";* limit t63 value: 0.5 ms", ";limit vout < 3.6 V", ";limit vout max 3.6 V", ";limit V(out) under 3.6 V", ";* limit: output under 0.5 V", "!* limit: output under 0.5 V", "!.tran 5m ; limit t63 value <= 0.5 ms", "!.tran 5m ;* limit t63 0.5 ms"] {
            assert_eq!(of(&[one]), [&one[1..]], "{one}");
        }
        assert_eq!(of(&["!.meas tran T63 when V(out)=0.632", ";limit t63 at most 0.5 ms"]), ["limit t63 at most 0.5 ms"]);
        for prose in [";* limit: see the specification", ";* limits: see page 3", ";Limit: see page 3",";Limit the input to < 30 V", ";Limit the input to max 30 V", ";Limit to < 30 V", "!.tran 5m ; R1 and C1 give 1 ms", ";Limit the input to < 30 V\nR1 < 1k is too fast"] {
            assert!(of(&[prose]).is_empty(), "{prose}");
        }
        // A heading over limits that are read.
        assert!(of(&["!* limits\n* limit t63 value <= 1 ms"]).is_empty() && of(&["!* Limits", "!* limit t63 value <= 1 ms"]).is_empty());
    }

    #[test]
    fn the_sample_has_one_pass_and_one_fail_and_says_so_first() {
        let (a, v) = sample();
        assert!(a.faults.is_empty(), "{:?}", a.faults);
        assert_eq!(v.iter().map(|x| (x.place[0].as_str(), x.answer.word())).collect::<Vec<_>>(), [("t63", "PASS"), ("vtop", "FAIL")], "{v:#?}");
        let h = headline(&v, 2);
        assert!(h.starts_with("1 of 2 checks failed. Failed: vtop: 4.9"), "{h}");
        assert!(h.contains("limit \u{2265} 4.99"), "{h}");
        assert_eq!(exit(&v), 3);
        assert!(words(&v).starts_with("FAIL"), "failures come first: {}", words(&v));
        // Each .meas is found by its verdict, so the window can show it beside the number.
        let by = |n: &str| a.meas.iter().find(|r| r.m.name == n).and_then(|r| for_meas(&v, r)).map(|x| x.answer.word());
        assert_eq!((by("t63"), by("vtop")), (Some("PASS"), Some("FAIL")));
    }

    #[test]
    fn a_meas_that_is_missing_or_has_no_number_is_not_checked_and_exit_is_5() {
        let a = rc(&[".meas tran never WHEN V(out)=1000"]);
        let l = limits("never value <= 1 s\nnot_there value <= 1 s").unwrap();
        let v = check(&a, &l);
        assert_eq!(v.iter().map(|x| x.answer.word()).collect::<Vec<_>>(), ["Not checked", "Not checked"], "{v:#?}");
        assert!(v[0].answer.why().contains("not found"), "{}", v[0].answer.why());
        assert_eq!(exit(&v), 5);
        let h = headline(&v, 2);
        assert!(h.starts_with("Not everything was checked: 0 of 2 checks passed, 2 not checked"), "{h}");
        assert_eq!(exit(&[]), 5, "no limit at all is not a pass");
    }

    #[test]
    fn a_meas_is_named_by_itself_in_the_first_line() {
        let (_, v) = sample();
        let h = headline(&v, 2);
        assert!(h.contains("Failed: vtop: ") && !h.contains("vtop value"), "{h}");
    }

    /// V(out) = V1 + V2: V2 stands on top of V1. `.dc V1 0 5 1 V2 0 10 10` draws two curves, 0 to 5 V and 10 to 15 V.
    fn two_sources(more: &[&str]) -> Answer {
        sweep(&[&[".dc V1 0 5 1 V2 0 10 10"][..], more].concat())
    }

    fn sweep(lines: &[&str]) -> Answer {
        let mut s = Sheet::default();
        let parts: [(&str, &str, &str, [&str; 2]); 3] = [("voltage", "V1", "0", ["a", "0"]), ("voltage", "V2", "0", ["out", "a"]), ("res", "R1", "1k", ["out", "0"])];
        for (k, (symbol, name, value, nets)) in parts.iter().enumerate() {
            let p = quarter_schematic::Placed::new(symbol, (k as i32 * 320, 0), Default::default(), name, value);
            s.items.extend(p.pins().into_iter().zip(nets).map(|(at, net)| Item::Flag(at, (*net).into())));
            s.items.push(Item::Part(p));
        }
        for (k, l) in lines.iter().enumerate() {
            s.items.push(Item::Text { at: (0, 400 + 48 * k as i32), text: l.to_string(), command: true, look: "Left 2".into() });
        }
        let a = work(&s, "two sources", None, &AtomicBool::new(false));
        assert!(a.faults.is_empty(), "{:?}", a.faults);
        a
    }

    fn said(v: &[Verdict]) -> Vec<(&str, &str)> {
        v.iter().map(|v| (v.place[0].as_str(), v.answer.word())).collect()
    }

    #[test]
    fn a_limit_holds_for_every_curve_of_a_two_source_sweep() {
        let v = check(&two_sources(&[]), &limits("V(out) max <= 6 V").unwrap());
        assert_eq!(said(&v), [("V(out) [V2=0]", "PASS"), ("V(out) [V2=10]", "FAIL")], "{v:#?}");
        assert!((v[0].value.unwrap() - 5.).abs() < 1e-6 && (v[1].value.unwrap() - 15.).abs() < 1e-6, "{v:#?}");
        assert_eq!(exit(&v), 3);
    }

    #[test]
    fn a_step_that_changes_the_points_of_the_sweep_keeps_the_curves_apart() {
        let v = check(&sweep(&[".step param st list 1 0.5", ".dc V1 0 5 {st} V2 0 10 10"]), &limits("V(out) max <= 6.5 V").unwrap());
        let got: Vec<(&str, f64)> = v.iter().map(|v| (v.answer.word(), v.value.unwrap_or(f64::NAN).round())).collect();
        assert_eq!(got, [("PASS", 5.), ("FAIL", 15.), ("PASS", 5.), ("FAIL", 15.)], "{v:#?}");
    }

    /// Runs that end elsewhere, and runs that do not have the same curves, are Not checked and never PASS.
    #[test]
    fn a_step_that_changes_the_range_of_the_sweep_is_not_checked() {
        for lines in [[".step param top list 5 6", ".dc V1 0 {top} 1 V2 0 10 10"], [".step param top list 0 10", ".dc V1 0 5 1 V2 0 {top} 5"]] {
            let v = check(&sweep(&lines), &limits("V(out) max <= 20 V").unwrap());
            assert!(!v.is_empty() && v.iter().all(|v| v.answer.word() == "Not checked"), "{lines:?}: {v:#?}");
        }
    }

    /// `.dc V1 0 {top} 1` with top 5 and 10. Held at 5 V out to 10, the shorter run had a mean of 3.75 V: its own is 2.5.
    #[test]
    fn a_step_that_changes_the_end_of_one_source_is_not_checked() {
        let v = check(&sweep(&[".step param top list 5 10", ".dc V1 0 {top} 1"]), &limits("V(out) mean >= 3 V").unwrap());
        assert!(!v.is_empty() && v.iter().all(|v| v.answer.word() == "Not checked"), "{v:#?}");
        // The first run has one point only, and the second goes up to 5 V.
        let v = check(&sweep(&[".step param top list 0.5 5", ".dc V1 0 {top} 1"]), &limits("V(out) max <= 3 V").unwrap());
        assert!(!v.is_empty() && v.iter().all(|v| v.answer.word() == "Not checked"), "{v:#?}");
    }

    /// A sweep that goes down, with other points in each run: 5 V to 0 V has an RMS of about 2.9 V in both.
    #[test]
    fn a_stepped_sweep_that_goes_down_keeps_its_values() {
        let v = check(&sweep(&[".step param st list 1 0.5", ".dc V1 5 0 {st}"]), &limits("V(out) rms <= 3.2 V").unwrap());
        assert!(v.len() == 2 && v.iter().all(|v| v.answer.word() == "PASS" && (v.value.unwrap() - 2.9).abs() < 0.03), "{v:#?}");
    }

    #[test]
    fn a_meas_of_a_two_source_sweep_is_held_once_for_each_curve() {
        let v = check(&two_sources(&[".meas dc m AVG V(out)"]), &limits("m value <= 6 V").unwrap());
        assert_eq!(said(&v), [("m [V2=0]", "PASS"), ("m [V2=10]", "FAIL")], "{v:#?}");
        assert!((v[0].value.unwrap() - 2.5).abs() < 1e-6 && (v[1].value.unwrap() - 12.5).abs() < 1e-6, "{v:#?}");
    }

    #[test]
    fn the_json_has_the_headline_the_exit_code_and_every_check() {
        let (_, v) = sample();
        let j = json(&v, 2, 2);
        assert_eq!(j["exit_code"], 3);
        assert_eq!((j["limits"].as_u64(), j["limits_in_the_drawing"].as_u64()), (Some(2), Some(2)));
        assert!(j["headline"].as_str().unwrap().starts_with("1 of 2 checks failed"));
        let c = j["checks"].as_array().unwrap();
        assert_eq!(c.iter().map(|x| x["verdict"].as_str().unwrap()).collect::<Vec<_>>(), ["PASS", "FAIL"]);
        assert_eq!(c[1]["of"], "vtop");
        assert!(c[1]["value"].as_f64().unwrap() < 4.99 && c[1]["least"].as_f64() == Some(4.99), "{}", c[1]);
    }
}
