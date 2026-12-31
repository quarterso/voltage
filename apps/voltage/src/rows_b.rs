//! The commands of the second half of the job list, by their names, and what their reports share. One place, so that the main
//! program has one line for all of them.

use quarter_report::{Report, Verdict};

use crate::cmd::Opts;

type Cli = fn(Vec<String>) -> Result<i32, String>;

/// Name, usage and what it runs.
const ALL: &[(&str, &str, Cli)] = &[
    ("board", crate::board_edit::USAGE, crate::board_edit::run),
    ("buses", crate::buses::USAGE, crate::buses::run),
    ("gerber", crate::gerber::USAGE, crate::gerber::run),
    ("gerber-check", crate::gerber_check::USAGE, crate::gerber_check::run),
    ("drawings", crate::drawings::USAGE, crate::drawings::run),
    ("fab", crate::fab::USAGE, crate::fab::run),
    ("stackup", crate::coupons::USAGE, crate::coupons::run),
    ("emc", crate::emc::USAGE, crate::emc::run),
    ("fault", crate::fault::USAGE, crate::fault::run),
    ("soak", crate::soak::USAGE, crate::soak::run),
    ("production", crate::production::USAGE, crate::production::run),
    ("document", crate::document::USAGE, crate::document::run),
    ("feasible", crate::feasible::USAGE, crate::feasible::run),
    ("compliance", crate::compliance::USAGE, crate::compliance::run),
];

pub fn has(name: &str) -> bool {
    ALL.iter().any(|c| c.0 == name)
}

pub fn usages() -> impl Iterator<Item = &'static str> {
    ALL.iter().map(|c| c.1)
}

pub fn cli(name: &str, args: impl Iterator<Item = String>) -> i32 {
    match ALL.iter().find(|c| c.0 == name) {
        Some(c) => crate::cmd::code((c.2)(args.collect())),
        None => 2,
    }
}

/// A report with what is the same in all of them.
pub fn report(title: &str, opts: &Opts, summary: String, place: &str, verdicts: Vec<Verdict>) -> Report {
    Report {
        title: title.into(),
        company: opts.company.clone(),
        made_by: format!("Voltage {}", env!("CARGO_PKG_VERSION")),
        date: quarter_report::today(),
        summary,
        places: vec![place.into()],
        limits: verdicts.len(),
        verdicts,
        ..Report::default()
    }
}

/// A cell that has to be a number.
pub fn needed(file: &str, row: &str, column: &str, cell: &str) -> Result<f64, String> {
    crate::cmd::number(file, row, column, cell)?.ok_or_else(|| format!("{file}: {row} has no {column}"))
}

/// An option that is a number above 0.
pub fn positive(own: &std::collections::BTreeMap<String, String>, name: &str) -> Result<Option<f64>, String> {
    own.get(name).map(|v| v.parse::<f64>().ok().filter(|v| v.is_finite() && *v > 0.).ok_or_else(|| format!("{name} is a number above 0, not \"{v}\""))).transpose()
}
