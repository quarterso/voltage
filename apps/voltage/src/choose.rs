//! `voltage choose NEEDS.csv CANDIDATES.csv` (row 64): which of some parts fit, from the ratings that a person copied from their
//! data sheets, with the derating that the person asks for and the hottest place the part will see.

use std::collections::BTreeSet;

use quarter_report::{Answer, Part, Report, Table};

use crate::cmd::{number, verdict};

pub const USAGE: &str = "usage: voltage choose NEEDS.csv CANDIDATES.csv [--ambient CELSIUS] [--json] [--company NAME] [--to PAGE.html|TABLE.xlsx]... [--force]\n         holds the ratings of candidate parts against what the circuit asks. NEEDS.csv: Quantity,Kind,Applied,Use at most %,Margin. Kind is max (the rating is the most the part stands, such as volts, watts or its highest temperature) or min (the rating is the least, such as its lowest temperature). With max, sizes are written without a sign: 30 for -30 V. The part may be used to that percentage of its rating (100 when empty), less the margin (0 when empty), in the unit of the quantity. CANDIDATES.csv: Part,Quantity,Rating,Full to C,Zero at C,Source, one row for each rating. A rating with Full to C and Zero at C falls on a straight line between them, and needs --ambient, the hottest air or case that the curve of the data sheet goes by; exit codes: 0 at least one part fits, 2 could not run, 3 none does, 5 none is known to fit, and a rating is missing";

/// How much of a rating is left at a temperature.
pub fn left(rating: f64, full: f64, zero: f64, at: f64) -> f64 {
    rating * ((zero - at) / (zero - full)).clamp(0., 1.)
}

struct Need {
    quantity: String,
    least: bool,
    applied: f64,
    percent: f64,
    margin: f64,
}

struct Rating {
    part: String,
    quantity: String,
    rating: f64,
    curve: Option<(f64, f64)>,
    source: String,
}

pub fn cli(args: impl Iterator<Item = String>) -> i32 {
    crate::cmd::code(run(args))
}

/// Whether a rating carries a need: the words, and yes, no or not known.
fn judge(n: &Need, r: Option<&Rating>, ambient: Option<f64>) -> (String, Option<bool>) {
    let Some(r) = r else { return ("no rating in the table".into(), None) };
    let at = match (r.curve, ambient) {
        (None, _) => r.rating,
        (Some(_), None) => return ("its rating falls with temperature, and --ambient is not given".into(), None),
        (Some((full, zero)), Some(t)) => left(r.rating, full, zero, t),
    };
    let allowed = if n.least { at + n.margin } else { at * n.percent / 100. - n.margin };
    let dust = 1e-9 * n.applied.abs().max(allowed.abs());
    let ok = if n.least { n.applied >= allowed - dust } else { n.applied <= allowed + dust };
    let fell = if r.curve.is_some() { format!(", {at:.4} at {} C", ambient.unwrap_or_default()) } else { String::new() };
    (format!("rated {}{fell}, {} {allowed:.4}, asked {}", r.rating, if n.least { "down to" } else { "usable to" }, n.applied), Some(ok))
}

fn run(args: impl Iterator<Item = String>) -> Result<i32, String> {
    let (files, own, opts) = crate::cmd::split(args, USAGE, &["--ambient"])?;
    let [needs_file, parts_file] = files.as_slice() else { return Err(USAGE.into()) };
    let ambient = match own.get("--ambient") {
        None => None,
        Some(v) => Some(v.parse::<f64>().ok().filter(|v| v.is_finite()).ok_or("--ambient is a temperature in C")?),
    };
    let needs_table = crate::table::read(needs_file, &["quantity", "kind", "applied", "use at most %", "margin"], &["quantity", "kind", "applied"])?;
    let mut needs: Vec<Need> = vec![];
    for row in &needs_table.rows {
        let quantity = needs_table.get(row, "quantity").to_string();
        if quantity.is_empty() || needs.iter().any(|n| n.quantity.eq_ignore_ascii_case(&quantity)) {
            return Err(format!("{needs_file}: a row has no Quantity, or {quantity} has two rows"));
        }
        let cell = |c: &str| number(needs_file, &quantity, c, needs_table.get(row, c));
        let least = match needs_table.get(row, "kind").to_lowercase().as_str() {
            "max" => false,
            "min" => true,
            k => return Err(format!("{needs_file}: {quantity}: Kind is max or min, not \"{k}\"")),
        };
        let applied = cell("applied")?.ok_or_else(|| format!("{needs_file}: {quantity}: Applied is empty"))?;
        // -40 V is less than 30 V as a number, and more as a stress.
        if !least && applied < 0. {
            return Err(format!("{needs_file}: {quantity}: Applied is below 0. With max, write the size without its sign"));
        }
        let percent = cell("use at most %")?;
        if percent.is_some_and(|p| least || p <= 0. || p > 100.) {
            return Err(format!("{needs_file}: {quantity}: Use at most % is above 0 and up to 100, and goes with max only"));
        }
        let margin = cell("margin")?.unwrap_or(0.);
        if margin < 0. {
            return Err(format!("{needs_file}: {quantity}: Margin is below 0"));
        }
        needs.push(Need { least, applied, percent: percent.unwrap_or(100.), margin, quantity });
    }
    let table = crate::table::read(parts_file, &["part", "quantity", "rating", "full to c", "zero at c", "source"], &["part", "quantity", "rating", "source"])?;
    let mut ratings: Vec<Rating> = vec![];
    for row in &table.rows {
        let (part, quantity) = (table.get(row, "part").to_string(), table.get(row, "quantity").to_string());
        let name = format!("{part} {quantity}");
        if part.is_empty() || quantity.is_empty() || ratings.iter().any(|r| r.part == part && r.quantity.eq_ignore_ascii_case(&quantity)) {
            return Err(format!("{parts_file}: a row has no Part or no Quantity, or {name} has two rows"));
        }
        if !needs.iter().any(|n| n.quantity.eq_ignore_ascii_case(&quantity)) {
            return Err(format!("{parts_file}: {name}: {needs_file} asks for no {quantity}. Write it the same way in both"));
        }
        let cell = |c: &str| number(parts_file, &name, c, table.get(row, c));
        let curve = match (cell("full to c")?, cell("zero at c")?) {
            (None, None) => None,
            (Some(a), Some(b)) if a < b => Some((a, b)),
            _ => return Err(format!("{parts_file}: {name}: Full to C and Zero at C go together, the second above the first")),
        };
        let rating = cell("rating")?.ok_or_else(|| format!("{parts_file}: {name}: Rating is empty"))?;
        let least = needs.iter().any(|n| n.least && n.quantity.eq_ignore_ascii_case(&quantity));
        if !least && rating < 0. {
            return Err(format!("{parts_file}: {name}: Rating is below 0. With max, write the size without its sign"));
        }
        if least && curve.is_some() {
            return Err(format!("{parts_file}: {name}: Full to C and Zero at C go with max only"));
        }
        ratings.push(Rating { rating, curve, source: table.get(row, "source").into(), part, quantity });
    }
    let mut names: Vec<&str> = vec![];
    ratings.iter().for_each(|r| if !names.contains(&r.part.as_str()) { names.push(&r.part) });
    let (mut fit, mut open, mut out): (Vec<&str>, Vec<&str>, Vec<&str>) = (vec![], vec![], vec![]);
    let mut rows = vec![];
    let mut more = String::new();
    for part in names {
        let mut found = BTreeSet::new();
        for n in &needs {
            let r = ratings.iter().find(|r| r.part == part && r.quantity.eq_ignore_ascii_case(&n.quantity));
            let (words, mut ok) = judge(n, r, ambient);
            let source = r.map_or("", |r| r.source.as_str());
            // A rating that nobody can look up is a memory, and not a rating.
            if ok == Some(true) && source.is_empty() {
                ok = None;
            }
            let word = match ok { Some(true) => "ok", Some(false) => "NO", None if r.is_some() && source.is_empty() => "not checked, no source", None => "not checked" };
            more += &format!("{part}, {}: {words}: {word}\n", n.quantity);
            rows.push(vec![part.into(), n.quantity.as_str().into(), words.into(), word.into(), source.into()]);
            found.insert(ok);
        }
        if found.contains(&Some(false)) { out.push(part) } else if found.contains(&None) { open.push(part) } else { fit.push(part) }
    }
    let list = |v: &[&str]| if v.is_empty() { "none".to_string() } else { v.join(", ") };
    let answer = if !fit.is_empty() {
        Answer::Held
    } else if !open.is_empty() {
        Answer::NotChecked(format!("Something is not known of {}.", open.join(", ")))
    } else {
        Answer::Crossed
    };
    let summary = format!("Fits: {}. Does not fit: {}. Not known: {}.", list(&fit), list(&out), list(&open));
    let verdicts = vec![verdict("Parts", "at least one fits every need", if fit.is_empty() { String::new() } else { fit.join(", ") }, answer)];
    let r = Report {
        title: "Choice of a part by its ratings".into(),
        company: opts.company.clone(),
        made_by: format!("Voltage {}", env!("CARGO_PKG_VERSION")),
        date: quarter_report::today(),
        summary,
        places: vec!["What".into()],
        limits: 1,
        verdicts,
        parts: vec![Part::Table(Table { title: "Every part against every need".into(), head: ["Part", "Quantity", "Found", "Answer", "Source"].map(String::from).into(), rows })],
        settings: ambient.map(|t| vec![("Ambient".to_string(), format!("{t} C"))]).unwrap_or_default(),
        sources: vec![crate::cmd::source(needs_file, &needs_table.bytes), crate::cmd::source(parts_file, &table.bytes)],
        last_word: "The ratings are the ones that you copied from the data sheets, for the conditions that stand beside them there. Voltage did not read a data sheet.".into(),
        ..Report::default()
    };
    crate::cmd::finish(&opts, &r, &more)
}
