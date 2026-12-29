//! A number from measured data, with its error and a verdict against theory: the slope of V against I, the time constant
//! of a step, the slope of an EMF against frequency. It lays the shared fit of `quarter_fit` over two columns of a table
//! and says, in the words of the other reports, held, crossed or not checked.
//!
//! The error is the 95 % interval of a least squares fit. It holds when the points have errors of one size, which a
//! meter with its own error at each range does not quite give; the page says so. Nothing here is a fit that a person has
//! not asked for: a verdict is never green when the fit has a doubt of its own.

use quarter_fit::{fit, t95, Fit, Model, MODELS};
use quarter_report::{sha256, text, Answer, Cell, Curve, Part, Plot, Report, Source, Table, Verdict};

use crate::lab::number;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Line,
    /// a e^(b x) + c, from the step on: a charge or a discharge.
    Exp,
    /// a (1 − e^(−b x)), from the step on: a charge that starts at nothing.
    Saturation,
    Power,
}

impl Kind {
    pub fn parse(word: &str) -> Option<Kind> {
        Some(match word.to_lowercase().as_str() {
            "line" | "linear" => Kind::Line,
            "exp" | "exponential" => Kind::Exp,
            "saturation" | "charge" => Kind::Saturation,
            "power" => Kind::Power,
            _ => return None,
        })
    }

    fn model(self) -> &'static Model {
        let name = match self { Kind::Line => "Line", Kind::Exp => "Exponential", Kind::Saturation => "Saturation", Kind::Power => "Power" };
        MODELS.iter().find(|m| m.name == name).expect("the shared fit has this model")
    }

    /// Whether x counts from the step, which is at 0 for the formula.
    fn from_the_step(self) -> bool {
        matches!(self, Kind::Exp | Kind::Saturation)
    }
}

/// What is asked of the data.
#[derive(Debug, Clone)]
pub struct Ask {
    pub x: String,
    pub y: String,
    pub kind: Kind,
    pub from: Option<String>,
    pub to: Option<String>,
    /// The column is raised to this power before the fit: r² against V for the e/m of the electron.
    pub y_power: Option<f64>,
    /// "slope=0.2128 mA/V ± 5 %"
    pub expect: Option<String>,
    /// "emratio N=130 R=0.1475 m I=1.50 A"
    pub derive: Option<String>,
    /// The unit of a column whose header names none, such as bench's "Peak to peak".
    pub x_unit: Option<String>,
    pub y_unit: Option<String>,
    /// "diameter": the y column is read as a diameter, and halved to the radius before anything is done with it. "radius" or none: as it stands.
    pub y_is: Option<String>,
}

/// One number of the answer, with its errors.
#[derive(Debug, Clone, PartialEq)]
pub struct Number {
    pub name: String,
    pub value: f64,
    /// One standard error.
    pub error: f64,
    /// Half of the 95 % interval.
    pub within: f64,
    /// "V/Hz", the plain unit.
    pub unit: String,
}

#[derive(Clone)]
pub struct Done {
    pub fit: Fit,
    pub numbers: Vec<Number>,
    /// The points that were fitted, with x as it stands in the file.
    pub x: Vec<f64>,
    pub y: Vec<f64>,
    pub curve: Vec<f64>,
    pub skipped: usize,
    pub model: &'static Model,
    pub kind: Kind,
    pub unit_x: String,
    pub unit_y: String,
    pub free: usize,
    /// The doubts that block a verdict, and what is only worth knowing.
    pub doubts: Vec<String>,
    pub notes: Vec<String>,
    pub t: f64,
    /// What goes on the page and is not in the data: the title of the lab, who made it and for whom, and the inputs that were
    /// typed (the resistor and the capacitor). The command fills them in.
    pub title: String,
    pub author: String,
    pub company: String,
    pub inputs: Vec<(String, String)>,
}

impl std::fmt::Debug for Done {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Done").field("model", &self.model.name).field("numbers", &self.numbers).field("doubts", &self.doubts).field("free", &self.free).finish()
    }
}

/// "Peak to peak (V)", "I [mA]" and "I/mA" have the units V, mA and mA.
pub fn unit_of(header: &str) -> String {
    let h = header.trim();
    for (open, close) in [('(', ')'), ('[', ']')] {
        if let (Some(i), true) = (h.rfind(open), h.ends_with(close)) {
            return h[i + 1..h.len() - 1].trim().to_string();
        }
    }
    // "I/mA", "U/V": what stands after the last slash, when it is a unit and not a sentence.
    match h.rsplit_once('/') {
        Some((a, u)) if !a.trim().is_empty() && !u.trim().is_empty() && u.trim().chars().count() <= 6 && !u.contains(char::is_whitespace) => u.trim().to_string(),
        _ => String::new(),
    }
}

/// A cell as a number. A file that is not comma separated writes decimals with a comma ("0,213"), as Excel does in many
/// countries.
fn cell_number(c: &str, decimal_comma: bool) -> Option<f64> {
    let c = c.trim();
    if decimal_comma && c.matches(',').count() == 1 && !c.contains('.') {
        return number(&c.replace(',', "."));
    }
    number(c)
}

fn column(head: &[String], name: &str) -> Result<usize, String> {
    let want = name.trim().to_lowercase();
    head.iter().position(|h| h.trim().to_lowercase() == want).ok_or_else(|| format!("There is no column called '{name}'. The columns are: {}", head.iter().map(|h| format!("'{}'", h.trim())).collect::<Vec<_>>().join(", ")))
}

fn power(unit: &str, n: Option<f64>) -> String {
    match n {
        None => unit.to_string(),
        Some(_) if unit.is_empty() => String::new(),
        Some(2.) => format!("{unit}²"),
        Some(n) => format!("{unit}^{n}"),
    }
}

/// Reads two columns by their headers and fits them. A row with an empty cell, or a cell that is no number, is left out and
/// counted.
pub fn run(table: &str, ask: &Ask) -> Result<Done, String> {
    // The delimiter is the character that divides every line alike, as a spreadsheet writes it: a count of commas would take a
    // file with decimal commas for a comma file.
    let delim = crate::csv::sniff_table(table);
    let rows = crate::csv::parse(table, delim);
    // A capture often has lines of text above its header: the header is the first line that has both columns.
    if rows.is_empty() {
        return Err("The file is empty.".into());
    }
    let has = |r: &Vec<String>, n: &str| column(r, n).is_ok();
    let Some(top) = rows.iter().take(20).position(|r| has(r, &ask.x) && has(r, &ask.y)) else {
        // The line that comes closest is shown, and not the title line above a header.
        let closest = rows.iter().take(20).enumerate().max_by_key(|(i, r)| (usize::from(has(r, &ask.x)) + usize::from(has(r, &ask.y)), std::cmp::Reverse(*i))).map_or(&rows[0], |(_, r)| r);
        return Err(format!("There is no header line with both columns in the first 20 lines ('{}' and '{}'). The closest line has: {}", ask.x.trim(), ask.y.trim(), closest.iter().map(|h| format!("'{}'", h.trim())).collect::<Vec<_>>().join(", ")));
    };
    let head = &rows[top];
    let (cx, cy) = (column(head, &ask.x)?, column(head, &ask.y)?);
    let unit_x = ask.x_unit.clone().unwrap_or_else(|| unit_of(&head[cx]));
    // A crop is written in the unit of the column or in a unit that fits it: "2 ms" on a column of microseconds is 2000. A bare
    // number stands as it is, and so does every crop of a column that names no unit.
    let crop = |flag: &str, t: &str| -> Result<f64, String> {
        match t.trim().parse::<f64>() {
            Ok(v) => Ok(v),
            Err(_) if unit_x.is_empty() => number(t).ok_or(format!("'{t}' is no number.")),
            Err(_) => scaled(t, &unit_x).map_err(|e| format!("{flag}: {e}")),
        }
    };
    let (from, to) = (ask.from.as_deref().map(|t| crop("--x-from", t)).transpose()?, ask.to.as_deref().map(|t| crop("--x-to", t)).transpose()?);
    let (mut x, mut y, mut skipped, mut holes) = (vec![], vec![], 0, 0);
    let comma = delim != ',';
    let (mut first_bad, mut first_hole) = (None, None);
    // Rows with a number behind the last column, and the first of them. Which column a number of theirs belongs to is not known.
    let (mut torn, mut first_torn) = (0, None);
    // Rows like "OL" and "OL" since the last point. With a point behind them they lie inside the data; a last line of words does not.
    let mut both: Vec<String> = vec![];
    let y_is = match ask.y_is.as_deref().map(str::to_lowercase).as_deref() {
        None | Some("radius") => 1.,
        Some("diameter") => 0.5,
        Some(other) => return Err(format!("--y-is is radius or diameter, not '{other}'.")),
    };
    let kind = crate::csv::Last::of(Some(head.as_slice()), crate::csv::width(head), &rows[top + 1..]);
    for r in rows.iter().skip(top + 1).filter(|r| r.iter().any(|c| !c.trim().is_empty())) {
        // A line of words under the table is no point.
        if let Some(row) = crate::csv::torn_under(head, r, &kind).filter(|_| r.iter().any(|c| cell_number(c, comma).is_some())) {
            torn += 1;
            first_torn.get_or_insert(row);
            continue;
        }
        match (r.get(cx).and_then(|c| cell_number(c, comma)), r.get(cy).and_then(|c| cell_number(c, comma))) {
            (Some(a), Some(b)) if a.is_finite() && b.is_finite() => {
                if from.is_none_or(|f| a >= f) && to.is_none_or(|t| a <= t) {
                    holes += both.len();
                    if let Some(first) = both.drain(..).next() {
                        first_hole.get_or_insert(first);
                    }
                    x.push(a);
                    y.push(b * y_is);
                }
            }
            _ => {
                skipped += 1;
                // Half a point: a cell with "OL", or an empty one beside a number. A row of words, as the units under a header, has none.
                let has = |i: usize| r.get(i).and_then(|c| cell_number(c, comma)).filter(|v| v.is_finite());
                let (a, b) = (has(cx), has(cy));
                let words = |i: usize| r.get(i).map_or("", |c| c.trim());
                if a.is_none() && b.is_none() && !x.is_empty() && !words(cx).is_empty() && !words(cy).is_empty() && words(cx) != head[cx].trim() {
                    both.push(format!("'{}' and '{}'", words(cx), words(cy)));
                }
                if a.is_some() != b.is_some() && a.is_none_or(|a| from.is_none_or(|f| a >= f) && to.is_none_or(|t| a <= t)) {
                    holes += 1;
                    first_hole.get_or_insert_with(|| format!("'{}' and '{}'", r.get(cx).map_or("", |c| c.trim()), r.get(cy).map_or("", |c| c.trim())));
                }
                first_bad.get_or_insert_with(|| format!("{} and {}", r.get(cx).map_or("(nothing)".into(), |c| format!("'{}'", c.trim())), r.get(cy).map_or("(nothing)".into(), |c| format!("'{}'", c.trim()))));
            }
        }
    }
    let model = ask.kind.model();
    if x.len() <= model.numbers.len() {
        let why = match &first_bad {
            Some(bad) => format!(" {skipped} rows were left out because a cell is not a number, the first with {bad}. A number is written with a point (0.213), or with a comma when the columns are separated by semicolons or tabs."),
            None => first_torn.as_ref().map_or(String::new(), |row| format!(" A row {row}. {}", crate::csv::TORN)),
        };
        return Err(format!("{} has {} numbers to find and only {} points were left. Nothing was fitted: there must be more points than numbers.{why}", model.name, model.numbers.len(), x.len()));
    }
    let unit_y = power(&ask.y_unit.clone().unwrap_or_else(|| unit_of(&head[cy])), ask.y_power);
    let fitted_y: Vec<f64> = match ask.y_power { Some(n) => y.iter().map(|v| v.powf(n)).collect(), None => y.clone() };
    // Where the step is. A saturation is at 0 there, also when the first point of the file comes later: counted from that point,
    // its tau came out too short. An exponential has the same tau from any point.
    let first = x.iter().copied().fold(f64::INFINITY, f64::min);
    let x0 = match ask.kind {
        Kind::Saturation => from.unwrap_or(first),
        Kind::Exp => first,
        Kind::Line | Kind::Power => 0.,
    };
    let shifted: Vec<f64> = x.iter().map(|v| v - x0).collect();
    let f = fit(model, &shifted, &fitted_y, None)?;
    let free = x.len() - model.numbers.len();
    let t = t95(free as f64);
    let (p, e, w) = (&f.numbers, &f.errors, &f.within);
    let per = |a: &str, b: &str| match (a.is_empty(), b.is_empty()) { (_, true) => a.to_string(), (true, false) => format!("1/{b}"), _ => format!("{a}/{b}") };
    let mut numbers = vec![];
    let mut add = |name: &str, i: usize, unit: String| numbers.push(Number { name: name.into(), value: p[i], error: e[i], within: w[i], unit });
    match ask.kind {
        Kind::Line => {
            add("intercept", 0, unit_y.clone());
            add("slope", 1, per(&unit_y, &unit_x));
        }
        Kind::Exp => {
            add("amplitude", 0, unit_y.clone());
            add("rate", 1, per("", &unit_x));
            add("final", 2, unit_y.clone());
        }
        Kind::Saturation => {
            add("final", 0, unit_y.clone());
            add("rate", 1, per("", &unit_x));
        }
        Kind::Power => {
            add("factor", 0, unit_y.clone());
            add("exponent", 1, String::new());
        }
    }
    // The time constant, with its error to the first order: tau = ±1/b, so its error is the error of b over b².
    if matches!(ask.kind, Kind::Exp | Kind::Saturation) && p[1] != 0. {
        let tau = if ask.kind == Kind::Exp { -1. / p[1] } else { 1. / p[1] };
        numbers.push(Number { name: "tau".into(), value: tau, error: e[1] / p[1].powi(2), within: w[1] / p[1].powi(2), unit: unit_x.clone() });
    }
    let mut notes_first = vec![];
    if y_is != 1. {
        notes_first.push("The y column was read as a diameter and halved to the radius.".to_string());
    }
    if let Some(text) = &ask.derive {
        let slope = numbers.iter().find(|n| n.name == "slope").ok_or("--derive emratio needs the slope of a line: use --model line with --y-power 2.")?.clone();
        let (n, note) = emratio(text, &slope, t)?;
        numbers.push(n);
        notes_first.extend(note);
    }
    // A number that may be zero is only worth a note, unless it is the one that is asked for.
    let asked = ask.expect.as_deref().and_then(|t| t.split('=').next()).map(|n| n.trim().to_lowercase());
    let letters = |n: &str| match (ask.kind, n) {
        (Kind::Line, "intercept") | (Kind::Exp, "amplitude") | (Kind::Saturation, "final") | (Kind::Power, "factor") => "a",
        (Kind::Line, "slope") | (_, "rate") | (_, "tau") | (Kind::Power, "exponent") => "b",
        (Kind::Exp, "final") => "c",
        _ => "?",
    };
    let (mut doubts, mut notes) = (vec![], notes_first);
    if ask.kind.from_the_step() && ask.from.is_none() {
        // Even a few flat samples before the step bend tau by more than its printed interval, and steps of the converter hide it
        // from the residuals. Only the person knows where the step is.
        doubts.push("The curve is taken to start at the first point of the file, and nothing says that this is the step. A flat stretch before the step, even a few samples, moves tau by more than the interval printed beside it. Cut the capture at the step with --x-from (0, when the trigger is at the step).".to_string());
    }
    if !quarter_report::ends_its_line(table) {
        // Half a number is a number too, and one wrong point at the end of a line moves its slope the most.
        doubts.push("The last row has no line break, as in a file that was cut off. If the file is whole, add an empty line at its end.".to_string());
    }
    if let Some(first) = first_hole {
        // A meter that says OL at the end of a line hides the points that would bend it.
        doubts.push(format!("{holes} of the rows have a number in one column and none in the other, or in neither, the first with {first}. What was measured there is not known. Fill them in, or leave them out on purpose: take the rows away, or cut with --x-from and --x-to."));
    }
    if let Some(row) = first_torn {
        doubts.push(format!("{torn} of the rows {} more cells than the header, and {} left out. The first {row}. {}", if torn == 1 { "has" } else { "have" }, if torn == 1 { "was" } else { "were" }, crate::csv::TORN));
    }
    // Settings above the header can name another sample interval than the times have, or another unit than the title of the
    // column. A slope against time and a time constant rest on both.
    if top > 0 {
        if let Ok((c, _)) = crate::scope::read_table_text(table) {
            let in_time = |cell: &str| crate::scope::unit(&unit_of(cell)).is_some_and(|u| u.1 == "s") || cell.trim() == c.time_name;
            if in_time(&head[cx]) || in_time(&head[cy]) {
                doubts.extend(crate::scope::time_differs(&c.notes).map(String::from));
            }
            for ch in c.channels.iter().filter(|ch| [cx, cy].iter().any(|i| head[*i].trim().starts_with(ch.name.as_str()))) {
                doubts.extend(crate::scope::unit_differs(&c.notes, &ch.name).map(String::from));
            }
        }
    }
    let step = quantum(&y);
    let dust = too_small_to_matter(&f, &numbers, ask.expect.as_deref(), &fitted_y);
    for d in &f.doubts {
        if let Some(why) = dust.as_ref().filter(|_| d.starts_with("The residuals keep one sign")) {
            notes.push(format!("{d} {why}"));
            continue;
        }
        // Steps of a converter make neighbouring points move together: long runs of one sign are then no bend of the curve.
        if d.starts_with("The residuals keep one sign") && ask.y_power.is_none() && step > 0.5 * f.off {
            notes.push(format!("{d} The data are in steps of {}, as large as what is left over, and steps make neighbouring points move together. That is what an 8-bit capture of a slow curve does, so it is not held against the fit.", shown(step, &unit_y)));
            continue;
        }
        let zero = model.numbers.iter().find(|n| d.starts_with(&format!("{n} is not significantly different from zero")));
        match zero {
            Some(n) if asked.as_deref().is_none_or(|a| letters(a) != *n) => notes.push(format!("{d} It does not matter for the number that is asked for.")),
            _ => doubts.push(d.clone()),
        }
    }
    // The verdict takes an interval of a line up to twice the tolerance, as a table of a few readings has. Then this is said.
    if let Some((e, at)) = ask.expect.as_deref().and_then(|t| expect(t, &numbers).ok()) {
        let n = &numbers[at];
        let tol = if n.value >= e.value { e.tolerance } else { e.low };
        if tol > 0. && n.within > tol {
            notes.push(format!("The 95 % interval of {} is ± {}, wider than the tolerance of ± {}: the true value can lie outside the tolerance when the fitted one is inside it.", n.name, shown(n.within, &n.unit), shown(tol, &n.unit)));
        }
    }
    let curve: Vec<f64> = shifted.iter().map(|v| model.value(p, *v)).collect();
    Ok(Done { fit: f, numbers, x, y: fitted_y, curve, skipped, model, kind: ask.kind, unit_x, unit_y, free, doubts, notes, t, title: String::new(), author: String::new(), company: String::new(), inputs: vec![] })
}

/// Why residuals that keep one sign cannot matter here. Rounded numbers of a perfect curve leave residuals of a millionth of
/// it, which run together as those of a wrong model do. They matter when a misfit of their size could move the number that is
/// asked for over its limit. One of a root mean square r moves number i by at most (its standard error) · √(degrees of
/// freedom), whatever its shape (Cauchy and Schwarz, on the linear equations of the fit). Ten times that has to fit between
/// the number and the edge of its tolerance, and the residuals have to be under a ten-thousandth of the span of the data: a
/// larger one is a real misfit, however wide the tolerance. With nothing asked, only a millionth of the span is taken for rounding.
fn too_small_to_matter(f: &Fit, numbers: &[Number], asked: Option<&str>, y: &[f64]) -> Option<String> {
    let (lo, hi) = y.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| (a.min(*v), b.max(*v)));
    let part = f.off / (hi - lo);
    if !(part.is_finite() && part <= 1e-4) {
        return None;
    }
    if let Some((e, at)) = asked.and_then(|t| expect(t, numbers).ok()) {
        let n = &numbers[at];
        let most = n.error * ((f.points - f.numbers.len()) as f64).sqrt();
        let room = (n.value - (e.value - e.low)).abs().min((e.value + e.tolerance - n.value).abs());
        return (most.is_finite() && 10. * most < room).then(|| format!("They are {part:.1e} of the span of the data. A misfit of that size moves {} by {} at the most, and its limit is {} away, so it is not held against the fit.", n.name, shown(most, &n.unit), shown(room, &n.unit)));
    }
    (part <= 1e-6).then(|| format!("They are {part:.1e} of the span of the data, which is the rounding of its numbers, so it is not held against the fit."))
}

/// The step of a converter: the smallest gap between values that are not the same, when most values are one of a few that
/// repeat. Smooth data have no such step, however close two of their points lie, and give 0.
fn quantum(y: &[f64]) -> f64 {
    let mut v: Vec<f64> = y.iter().copied().filter(|v| v.is_finite()).collect();
    v.sort_by(f64::total_cmp);
    let range = v.last().zip(v.first()).map_or(0., |(a, b)| a - b);
    let gaps: Vec<f64> = v.windows(2).map(|w| w[1] - w[0]).filter(|g| *g > 1e-9 * range).collect();
    // Distinct values, one more than the gaps: fewer than half of the points.
    if v.len() < 12 || (gaps.len() + 1) * 2 > v.len() { 0. } else { gaps.into_iter().fold(f64::INFINITY, f64::min) }
}

/// A unit as the power of ten of its prefix and what it is a prefix of: "mA" is (-3, "A"), "kg" is (3, "g"), "m" is (0, "m"). Squares
/// keep their prefix, since a prefix of a square is squared too.
fn split(unit: &str) -> (i32, String) {
    const CORES: [&str; 17] = ["V", "A", "Ω", "ohm", "s", "Hz", "F", "H", "W", "T", "m", "g", "C", "Wb", "S", "J", "Pa"];
    let mut chars = unit.chars();
    let k = match chars.next() { Some('k') => 3, Some('M') => 6, Some('G') => 9, Some('m') => -3, Some('u') | Some('µ') => -6, Some('n') => -9, Some('p') => -12, _ => return (0, unit.into()) };
    let rest = chars.as_str();
    if CORES.contains(&rest) { (k, rest.into()) } else { (0, unit.into()) }
}

/// How much `unit` is of `base`: 1000 for mA of A, 1e-3 for ms of s and for 1 mA of 1 A. `None` where they are not one unit. The
/// powers of ten are subtracted before they are taken, so that 1 ms of µs is 1000 and not 1000.0000000000001.
fn factor(unit: &str, base: &str) -> Option<f64> {
    let (a, b) = (split(unit), split(base));
    (a.1 == b.1).then(|| 10f64.powi(a.0 - b.0))
}

/// A number with its unit, in the base unit of the data: "6.317 mV/Hz" held against "V/Hz" is 0.006317.
fn scaled(written: &str, base: &str) -> Result<f64, String> {
    let written = written.trim();
    let end = (1..=written.len()).rev().filter(|i| written.is_char_boundary(*i)).find(|i| written[..*i].parse::<f64>().is_ok()).ok_or(format!("'{written}' does not begin with a number."))?;
    let (value, unit) = (written[..end].parse::<f64>().unwrap_or(f64::NAN), written[end..].trim());
    let (un, ud) = unit.split_once('/').map_or((unit, ""), |(a, b)| (a.trim(), b.trim()));
    let (bn, bd) = base.split_once('/').map_or((base, ""), |(a, b)| (a, b));
    let bad = || if base.is_empty() {
        format!("The unit '{unit}' cannot be held against data that has no unit: the header of the column names none. Give it with --x-unit or --y-unit, or name it in the header as 'I (mA)', 'I [mA]' or 'I/mA'.")
    } else {
        format!("The unit '{unit}' does not fit the data, which is in '{base}'.")
    };
    let top = factor(un, bn).ok_or_else(bad)?;
    let bottom = factor(ud, bd).ok_or_else(bad)?;
    Ok(value * top / bottom)
}

/// What a person expects, as `NAME=VALUE UNIT ± TOLERANCE`.
#[derive(Debug, Clone, PartialEq)]
pub struct Expect {
    pub name: String,
    pub value: f64,
    /// How far from it still counts, in the plain unit.
    pub tolerance: f64,
    /// How far below it still counts. The same as `tolerance`, unless it was written `up X % down Y %`.
    pub low: f64,
    pub text: String,
}

pub fn expect(written: &str, numbers: &[Number]) -> Result<(Expect, usize), String> {
    let written = &written.replace("+/-", "±").replace("+-", "±");
    let (name, rest) = written.split_once('=').ok_or("An expectation is written NAME=VALUE UNIT ± TOLERANCE, such as slope=0.2128 mA/V ± 5 %.")?;
    let name = name.trim().to_lowercase();
    let at = numbers.iter().position(|n| n.name == name).ok_or_else(|| format!("This fit has no number called '{name}'. It has: {}.", numbers.iter().map(|n| n.name.as_str()).collect::<Vec<_>>().join(", ")))?;
    // "1 ms up 6.05 % down 5.95 %": a tolerance that is not the same on both sides, as a product of two parts has.
    let sided = rest.split_once(" up ").and_then(|(v, ud)| ud.split_once(" down ").map(|(u, d)| (v, u, d)));
    let (value, tol) = if sided.is_some() { (sided.map_or(rest, |x| x.0), "") } else { rest.split_once('±').map_or((rest, ""), |(a, b)| (a, b)) };
    let base = &numbers[at].unit;
    let value = scaled(value, base)?;
    let percent = |t: &str| -> Result<f64, String> { Ok(t.trim().strip_suffix('%').and_then(|p| p.trim().parse::<f64>().ok()).filter(|p| p.is_finite() && *p >= 0.).ok_or_else(|| format!("'{}' is no tolerance in percent.", t.trim()))? / 100. * value.abs()) };
    if let Some((_, up, down)) = sided {
        let (high, low) = (percent(up)?, percent(down)?);
        return Ok((Expect { name, value, tolerance: high, low, text: written.trim().to_string() }, at));
    }
    let tolerance = match tol.trim() {
        "" => 0.,
        t => match t.strip_suffix('%') {
            Some(p) => p.trim().parse::<f64>().map_err(|_| format!("'{t}' is no tolerance."))? / 100. * value.abs(),
            None => scaled(t, base)?.abs(),
        },
    };
    Ok((Expect { name, value, tolerance, low: tolerance, text: written.trim().to_string() }, at))
}

/// Held, crossed or not checked: never held when the fit has a doubt, a poor R² or too few degrees of freedom.
pub fn verdict(d: &Done, n: &Number, e: &Expect) -> Answer {
    if let Some(first) = d.doubts.first() {
        return Answer::NotChecked(format!("The fit has a doubt of its own: {first}"));
    }
    if d.fit.explained < 0.9 {
        return Answer::NotChecked(format!("R² is {}, under 0.9: the curve explains too little for its numbers to be held against anything.", d.fit.r_squared()));
    }
    if d.free < 2 {
        return Answer::NotChecked(format!("Only {} degree{} of freedom are left, so the 95 % interval is too wide to say anything.", d.free, if d.free == 1 { "" } else { "s" }));
    }
    let off = (n.value - e.value).abs();
    // The tolerance on the side where the value lies.
    let tol = if n.value >= e.value { e.tolerance } else { e.low };
    // Further from it than the tolerance and the interval together: not the same.
    if off > n.within + tol {
        return Answer::Crossed;
    }
    // Nothing was said about how close is close enough: only a narrow interval says anything then.
    if tol <= 0. && n.within > 0.1 * e.value.abs() {
        return Answer::NotChecked(format!("No tolerance was given, and the 95 % interval is ± {}, more than a tenth of the expected {}. An interval that wide overlaps nearly anything. Write the tolerance, as in ± 5 %, or take more points.", shown(n.within, &n.unit), shown(e.value, &n.unit)));
    }
    // The expected value is inside, but so is nearly everything, when the interval is far wider than what was asked. The interval
    // of a curve is only approximate, and half of a charge gives its tau loosely: there it may be no wider than the tolerance.
    let (most, times) = if d.kind == Kind::Line { (2. * tol, "twice ") } else { (tol, "") };
    if tol > 0. && n.within > most {
        let more = (d.fit.points + 1..=400).find(|m| {
            let k = d.model.numbers.len();
            n.within * (quarter_fit::t95((*m - k) as f64) / d.t) * (d.fit.points as f64 / *m as f64).sqrt() <= most
        });
        let advice = more.map_or(" No number of points of this size of noise would be enough.".to_string(), |m| format!(" With the same noise, about {m} points would be enough."));
        return Answer::NotChecked(format!("The data are too loose to hold the expectation to its tolerance: the 95 % interval is ± {}, more than {times}the ± {} that was asked.{advice}", shown(n.within, &n.unit), shown(tol, &n.unit)));
    }
    // Agreeing means that the value is inside what was asked. An interval that merely reaches into the tolerance does not make
    // a value outside it agree: the data cannot then say either way.
    if tol > 0. && off > tol {
        return Answer::NotChecked(format!("The fitted value, {}, is {} from the expected {}: outside the tolerance of ± {}, though its 95 % interval of ± {} reaches into it. The data neither agree nor disagree within the tolerance. Take more points, or a cleaner capture.", shown(n.value, &n.unit), shown(off, &n.unit), shown(e.value, &n.unit), shown(tol, &n.unit), shown(n.within, &n.unit)));
    }
    Answer::Held
}

/// A number as a person would write it on a form: 10 kΩ, not 10.0 kΩ.
fn plain(v: f64, unit: &str) -> String {
    let t = text(v, unit);
    match t.split_once(' ') {
        Some((n, u)) if n.contains('.') => format!("{} {u}", n.trim_end_matches('0').trim_end_matches('.')),
        _ => t,
    }
}

/// The resistor and the capacitor as they stand on the page: "10 kΩ ± 1 %".
pub fn rc_inputs(r: &str, c: &str) -> Result<Vec<(String, String)>, String> {
    let ((rv, rt), (cv, ct)) = (bench_part("--r", r, "resistor", "Ω")?, bench_part("--c", c, "capacitor", "F")?);
    let side = |v: f64, unit: &str, t: Option<f64>| t.map_or(format!("{} (no tolerance given)", plain(v, unit)), |t| format!("{} ± {} %", plain(v, unit), (t * 1e6).round() / 1e4));
    let (high, low) = ((1. + rt.unwrap_or(0.)) * (1. + ct.unwrap_or(0.)) - 1., 1. - (1. - rt.unwrap_or(0.)) * (1. - ct.unwrap_or(0.)));
    Ok(vec![
        ("Resistor R".into(), side(rv, "Ω", rt)),
        ("Capacitor C".into(), side(cv, "F", ct)),
        ("Expected tau = R × C".into(), format!("{}, up to {} % over and {} % under", plain(rv * cv, "s"), (high * 1e6).round() / 1e4, (low * 1e6).round() / 1e4)),
    ])
}

/// A part as a person writes it on the bench: "10 kΩ ± 1 %", "100 nF ± 5 %". Its value, the tolerance as a fraction when one
/// was written, and the unit it was given in, if any.
fn bench_part(flag: &str, text: &str, what: &str, unit: &str) -> Result<(f64, Option<f64>), String> {
    let written = text.replace("+/-", "±").replace("+-", "±");
    let (value, tol) = written.split_once('±').map_or((written.as_str(), ""), |(a, b)| (a, b));
    let v = number(value).filter(|v| v.is_finite() && *v > 0.).ok_or_else(|| format!("{flag} is the {what} with its tolerance, such as '{}'. '{text}' has no {what} in it.", if unit == "Ω" { "10 kΩ ± 1 %" } else { "100 nF ± 5 %" }))?;
    if let Some(u) = crate::lab::unit_name(value).filter(|u| *u != unit) {
        return Err(format!("{flag} is a {what}, in {unit}, and '{text}' is in {u}."));
    }
    let tolerance = match tol.trim() {
        "" => None,
        t => Some(t.strip_suffix('%').and_then(|n| n.trim().parse::<f64>().ok()).filter(|p| p.is_finite() && (0. ..100.).contains(p)).ok_or_else(|| format!("The tolerance in '{text}' is a percent, such as ± 5 %."))? / 100.),
    };
    Ok((v, tolerance))
}

/// What an RC step is expected to give: tau = R times C, with the tolerance of the two parts added as a worst case. The parts are
/// the nominal ones, as written on them or on the bag, and nobody measured them: the page says so. Gives the expectation as
/// `--expect` would write it, and the words for the page.
pub fn rc_expect(r: &str, c: &str) -> Result<(String, String), String> {
    let ((rv, rt), (cv, ct)) = (bench_part("--r", r, "resistor", "Ω")?, bench_part("--c", c, "capacitor", "F")?);
    let tau = rv * cv;
    // Both parts high is (1+r)(1+c)-1 over, and both low is 1-(1-r)(1-c) under: not the same number.
    let (rt0, ct0) = (rt.unwrap_or(0.), ct.unwrap_or(0.));
    let (high, low) = ((1. + rt0) * (1. + ct0) - 1., 1. - (1. - rt0) * (1. - ct0));
    let expect = if high > 0. { format!("tau={tau:.9e} s up {:.4} % down {:.4} %", high * 100., low * 100.) } else { format!("tau={tau:.9e} s") };
    let side = |name: &str, t: Option<f64>| t.map_or(format!("{name} with no tolerance, which counts as exact"), |t| format!("{name} ± {} %", t * 100.));
    let mut note = format!("Expected: tau = R × C = {} × {} = {}. The parts are the nominal ones that were typed, not measured: {} and {}", shown(rv, "Ω"), shown(cv, "F"), shown(tau, "s"), side("R", rt), side("C", ct));
    if high > 0. {
        note += &format!(". Together, as a worst case with both off the same way, tau may be {:.2} % over or {:.2} % under the nominal value, which is the tolerance of the verdict", high * 100., low * 100.);
    }
    note += ". The output resistance of the generator and the load of the probe are not counted: they add to R and to C, and a 50 Ω generator on 10 kΩ is already 0.5 %.";
    Ok((expect, note))
}

const MU0: f64 = 1.256_637_062_12e-6;

/// "R=0.1475±0.0005 m": a value, its error and its unit as a factor to the base unit.
fn given(text: &str, bases: &[(&str, f64)]) -> Result<(f64, f64, bool), String> {
    let (value, unit) = text.split_once(' ').map_or((text, ""), |(a, b)| (a, b.trim()));
    let (v, err) = value.split_once('±').map_or((value, None), |(a, b)| (a, Some(b)));
    let k = bases.iter().find(|b| b.0 == unit).ok_or_else(|| format!("The unit '{unit}' in '{text}' is not one of {}.", bases.iter().map(|b| format!("'{}'", b.0)).collect::<Vec<_>>().join(", ")))?.1;
    let num = |t: &str| t.trim().parse::<f64>().map_err(|_| format!("'{t}' in '{text}' is no number."));
    Ok((num(v)? * k, err.map(num).transpose()?.unwrap_or(0.) * k, err.is_some()))
}

/// The e/m of the electron from the slope of r² against V, for a Helmholtz pair: B = (4/5)^1.5 μ0 N I / R at the middle,
/// and r² = 2 V / ((e/m) B²), so e/m = 2 / (slope B²). The errors of N, R and I count once each in B, and B counts twice;
/// the error of the slope counts once. They add in quadrature, and the 95 % uses the t of the fit, which is wider than it
/// needs to be for the parts that are not from the fit.
fn emratio(text: &str, slope: &Number, t: f64) -> Result<(Number, Vec<String>), String> {
    let mut words = text.split_whitespace();
    if words.next() != Some("emratio") {
        return Err("--derive is written: emratio N=130 R=0.1475 m I=1.50 A. Errors follow ±: R=0.1475±0.0005 m.".into());
    }
    // KEY=VALUE, and what follows up to the next KEY is its unit.
    let mut keyed: Vec<(String, String)> = vec![];
    for w in words {
        match w.split_once('=') {
            Some((k, v)) => keyed.push((k.to_uppercase(), v.to_string())),
            None => keyed.last_mut().ok_or("--derive: a unit stands after its value.")?.1 += &format!(" {w}"),
        }
    }
    let get = |k: &str, bases: &[(&str, f64)]| -> Result<(f64, f64, bool), String> { given(&keyed.iter().find(|x| x.0 == k).ok_or_else(|| format!("--derive needs {k}=, as in emratio N=130 R=0.1475 m I=1.50 A."))?.1, bases) };
    let ((n, en, hn), (r, er, hr), (i, ei, hi)) = (get("N", &[("", 1.)])?, get("R", &[("m", 1.), ("cm", 0.01), ("mm", 1e-3)])?, get("I", &[("A", 1.), ("mA", 1e-3)])?);
    // The slope has to be in m² per V, or in a unit that is one of them.
    let (top, bottom) = slope.unit.split_once('/').ok_or("The slope has no unit. Name the columns with their units: 'V (V)' and 'r (m)'.")?;
    let to_m2 = [("m²", 1.), ("cm²", 1e-4), ("mm²", 1e-6)].iter().find(|u| u.0 == top).ok_or_else(|| format!("r² is in '{top}': give r in m, cm or mm."))?.1;
    if bottom != "V" {
        return Err(format!("x is in '{bottom}': the voltage has to be in V."));
    }
    let k = 0.8f64.powf(1.5) * MU0 * n / r;
    let b = k * i;
    let s = slope.value * to_m2;
    let em = 2. / (s * b * b);
    let rel_b = ((en / n).powi(2) + (er / r).powi(2) + (ei / i).powi(2)).sqrt();
    let rel = ((slope.error / slope.value).powi(2) + (2. * rel_b).powi(2)).sqrt();
    let mut notes = vec![format!("B = (4/5)^1.5 · μ0 · N · I / R = {} at the middle of the pair. A uniform field at the beam is assumed: a real pair is weaker off the middle, and then e/m comes out too large.", text_b(b))];
    let missing: Vec<&str> = [("N", hn), ("R", hr), ("I", hi)].iter().filter(|x| !x.1).map(|x| x.0).collect();
    if !missing.is_empty() {
        notes.push(format!("No error was given for {}, so it counts as exact. Write it after ±: I=1.50±0.01 A.", missing.join(", ")));
    }
    notes.push(format!("The error of e/m adds in quadrature the error of the slope ({:.2} %) and twice the error of B ({:.2} %, from N, R and I).", slope.error / slope.value * 100., rel_b * 100.));
    Ok((Number { name: "emratio".into(), value: em, error: em * rel, within: t * em * rel, unit: "C/kg".into() }, notes))
}

fn text_b(b: f64) -> String {
    text(b, "T")
}

fn shown(v: f64, unit: &str) -> String {
    // A rate is written plain: the prefix of "1/s" would read "m1/s", which is no unit.
    if unit.starts_with("1/") && v.is_finite() && v != 0. {
        let places = (2 - v.abs().log10().floor() as i32).max(0) as usize;
        return format!("{v:.places$} {unit}");
    }
    text(v, unit)
}

/// The page: numbers with their errors, the curve with its fit, and how it was worked out.
pub fn report(d: &Done, ask: &Ask, name: &str, bytes: &[u8]) -> Result<Report, String> {
    let mut verdicts = vec![];
    if let Some(w) = &ask.expect {
        let (e, at) = expect(w, &d.numbers)?;
        let n = &d.numbers[at];
        // The range that decides the verdict, as it is: the page prints it with the digits that it needs, and no other.
        let printed = (e.value - if e.low > 0. { e.low } else { n.within }, e.value + if e.tolerance > 0. { e.tolerance } else { n.within });
        verdicts.push(Verdict {
            place: vec![n.name.clone()],
            what: "Fit against expected".into(),
            value: Some(n.value),
            found: format!("{} ± {}, 95 %", shown(n.value, &n.unit), shown(n.within, &n.unit)),
            // Agreeing is lying inside the tolerance. With none, it is lying inside the interval of the fit around the expected value.
            least: Some(printed.0),
            most: Some(printed.1),
            unit: n.unit.clone(),
            answer: verdict(d, n, &e),
        });
    }
    let mut r = Report {
        title: if d.title.is_empty() { format!("{} against {}", ask.y.trim(), ask.x.trim()) } else { d.title.clone() },
        company: d.company.clone(),
        made_by: format!("Voltage {}", env!("CARGO_PKG_VERSION")),
        date: quarter_report::today(),
        summary: format!("{} fitted to {} points{}.{}{}", d.model.name, d.fit.points, if d.skipped > 0 { format!(", {} rows left out because a cell was empty or not a number", d.skipped) } else { String::new() }, if String::from_utf8_lossy(bytes).trim_start_matches('\u{feff}').starts_with("Made up by Quarter") { " Made up by Quarter as an example: the file says that nobody measured these data." } else { "" }, if d.author.is_empty() { String::new() } else { format!(" Made by {}.", d.author) }),
        places: vec!["Number".into()],
        verdicts,
        by_word: vec![],
        how: vec![
            format!("The model is {}, fitted by least squares (Levenberg and Marquardt), the same code that is held to NIST's certified values for Norris, Misra1a, BoxBOD, DanWood and Pontius.", d.model.formula),
            format!("± is half of the 95 % confidence interval: the standard error times Student's t for {} degrees of freedom, {:.3}. {}", d.free, d.t, d.model.plus_minus()),
            "It counts no error of x, and it does not weigh a point by the error of the meter at its range.".into(),
            "A time constant is the inverse of the rate b. Its error is worked out to the first order: the error of b over b squared.".into(),
            "A verdict is held when the fitted value lies within the expected value plus or minus the tolerance, which is the range printed beside it (printed to the digit that it needs, as the verdict uses it), and the ± of its 95 % interval is not more than the tolerance (for a line, not more than twice the tolerance). It is crossed when the value lies further from the expected one than the tolerance and the interval together. Between the two, where the value is outside the tolerance and its interval reaches into it, it is not checked. With no tolerance given, the interval has to be narrower than a tenth of the expected value, and the range is the interval. It is also not checked, and never held, when the fit has a doubt of its own, when R² is under 0.9 or when fewer than 2 degrees of freedom are left.".into(),
        ],
        settings: if d.author.is_empty() { vec![] } else { vec![("Author".to_string(), d.author.clone())] },
        sources: vec![Source { name: name.into(), sha256: sha256(bytes) }],
        last_word: "This page shows what the data say. Whether the result is good enough for the lab is for the student to judge.".into(),
        ..Report::default()
    };
    // What was typed and what was read, before what was found.
    let crop = match (&ask.from, &ask.to) {
        (None, None) => "none: every point of the file".to_string(),
        (Some(a), None) => format!("x from {}", a.trim()),
        (None, Some(b)) => format!("x to {}", b.trim()),
        (Some(a), Some(b)) => format!("x from {} to {}", a.trim(), b.trim()),
    };
    let mut inputs: Vec<(String, String)> = d.inputs.clone();
    inputs.extend([
        ("Model".into(), format!("{}: {}", d.model.name, d.model.formula)),
        ("x column".into(), ask.x.trim().to_string()),
        ("y column".into(), ask.y.trim().to_string()),
        ("Crop".into(), crop),
        ("Points used".into(), format!("{}{}", d.fit.points, if d.skipped > 0 { format!(", {} rows left out", d.skipped) } else { String::new() })),
        ("File".into(), name.to_string()),
        ("SHA-256".into(), sha256(bytes)),
    ]);
    r.parts.push(Part::Table(Table { title: "Inputs".into(), head: ["Input", "Value"].map(String::from).into(), rows: inputs.into_iter().map(|(a, b)| vec![Cell::from(a), Cell::from(b)]).collect() }));
    // The unit stands in the name, in the plain unit that the workbook holds: "tau (s)".
    let rows = d.numbers.iter().map(|n| vec![Cell::from(if n.unit.is_empty() { n.name.clone() } else { format!("{} ({})", n.name, n.unit) }), Cell::Shown(n.value, shown(n.value, &n.unit)), Cell::Shown(n.within, shown(n.within, &n.unit)), Cell::Shown(n.error, shown(n.error, &n.unit))]).collect();
    r.parts.push(Part::Table(Table { title: "What the data give".into(), head: ["Number", "Value", "± (95 %)", "Standard error"].map(String::from).into(), rows }));
    r.parts.push(Part::Facts(vec![
        ("Model".into(), format!("{}: {}", d.model.name, d.model.formula)),
        ("Points".into(), d.fit.points.to_string()),
        ("Degrees of freedom".into(), d.free.to_string()),
        ("R²".into(), d.fit.r_squared()),
        ("Residual standard deviation".into(), shown(d.fit.off, &d.unit_y)),
    ]));
    if !d.doubts.is_empty() {
        r.parts.push(Part::Head("Doubts".into()));
        r.parts.push(Part::List(d.doubts.clone()));
    }
    if !d.notes.is_empty() {
        r.parts.push(Part::Head("Worth knowing".into()));
        r.parts.push(Part::List(d.notes.clone()));
    }
    let residual: Vec<f64> = d.y.iter().zip(&d.curve).map(|(a, b)| a - b).collect();
    let (xl, yl) = (label_of(&ask.x), label_of(&ask.y));
    let plot = |name: &str, y_label: &str, dots: bool, over: Vec<(String, Vec<f64>)>, zero: bool| Plot { x_label: xl.clone(), x_unit: d.unit_x.clone(), y_label: y_label.into(), y_unit: d.unit_y.clone(), name: name.into(), dots, over, zero };
    r.parts.push(Part::Curve(Curve { title: "Data and fit".into(), aside: d.model.formula.into(), x: d.x.clone(), y: d.y.clone(), plot: Some(plot("Data", &yl, true, vec![("Fit".into(), d.curve.clone())], false)), ..Curve::default() }));
    r.parts.push(Part::Curve(Curve { title: "What is left (data − fit)".into(), aside: "a curve of the right kind leaves points that change sign as a coin does".into(), x: d.x.clone(), y: residual.clone(), plot: Some(plot("Data − fit", "Residual", true, vec![], true)), ..Curve::default() }));
    // The same for the workbook, with the unit in each head.
    let head = |name: &str, unit: &str| if unit.is_empty() { name.to_string() } else { format!("{name} ({unit})") };
    let rows = (0..d.x.len()).map(|i| vec![Cell::Value(d.x[i], ""), Cell::Value(d.y[i], ""), Cell::Value(d.curve[i], ""), Cell::Value(residual[i], "")]).collect();
    r.parts.push(Part::Sheet(Table { title: "Data and fit".into(), head: vec![head(&xl, &d.unit_x), head("Measured", &d.unit_y), head("Fit", &d.unit_y), head("Residual", &d.unit_y)], rows }));
    Ok(r)
}

/// A column's name without the unit in its header: "Time (s)" is "Time", "I [mA]" is "I", "I/mA" is "I".
fn label_of(header: &str) -> String {
    let h = header.trim();
    if unit_of(h).is_empty() {
        return h.to_string();
    }
    let cut = h.rfind(['(', '[']).or_else(|| h.rfind('/')).unwrap_or(h.len());
    h[..cut].trim().to_string()
}

/// Words for a terminal.
pub fn words(d: &Done, r: &Report) -> String {
    let mut s = format!("{}\n", r.summary);
    for n in &d.numbers {
        s += &format!("{} = {} ± {} (95 %)\n", n.name, shown(n.value, &n.unit), shown(n.within, &n.unit));
    }
    s += &format!("R² {}, {} degrees of freedom\n", d.fit.r_squared(), d.free);
    d.doubts.iter().for_each(|x| s += &format!("[doubt] {x}\n"));
    d.notes.iter().for_each(|x| s += &format!("[note]  {x}\n"));
    for v in &r.verdicts {
        let tag = match v.answer { Answer::Crossed => "[DISAGREE]   ", Answer::NotChecked(_) => "[not checked]", Answer::Held => "[agree]      " };
        s += format!("{tag} {} {}: {}, acceptable {}. {}", v.place.join(" "), v.what.to_lowercase(), v.found, v.range(), v.answer.why()).trim_end();
        s += "\n";
    }
    s
}
