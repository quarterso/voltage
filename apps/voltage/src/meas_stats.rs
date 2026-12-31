//! What a `.meas` came to over the runs of a `.step`, such as a Monte Carlo run: the spread, a histogram, and how many
//! runs pass its limit (the yield). A run in which it was not found is counted as that, never as a value or a pass.

use quarter_report::limits::{Answer as Held, Verdict};

use crate::sim_check::for_meas;
use crate::work::MeasRow;

/// The bars of a histogram.
const BINS: usize = 12;

#[derive(Debug, Clone, PartialEq)]
pub struct Stat {
    pub name: String,
    pub unit: &'static str,
    /// The runs that gave a value, and those that gave none.
    pub found: usize,
    pub missing: usize,
    pub min: f64,
    pub max: f64,
    pub mean: f64,
    /// Over n - 1.
    pub sd: f64,
    /// Runs with a limit of it: how many pass, fail and are not checked. All 0 without a limit.
    pub passed: usize,
    pub failed: usize,
    pub open: usize,
    /// How many runs fall into each of the equal parts from min to max.
    pub bins: Vec<usize>,
}

/// One for each `.meas` that has values from three runs or more.
pub fn over(meas: &[MeasRow], verdicts: &[Verdict]) -> Vec<Stat> {
    let mut names: Vec<&str> = vec![];
    for r in meas.iter().filter(|r| r.step.is_some()) {
        if !names.contains(&r.m.name.as_str()) {
            names.push(&r.m.name);
        }
    }
    names.into_iter().filter_map(|name| {
        let runs: Vec<&MeasRow> = meas.iter().filter(|r| r.step.is_some() && r.m.name == name).collect();
        let values: Vec<f64> = runs.iter().filter_map(|r| r.m.value).filter(|v| v.is_finite()).collect();
        let n = values.len();
        if n < 3 {
            return None;
        }
        let (min, max) = values.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| (a.min(*v), b.max(*v)));
        let mean = values.iter().sum::<f64>() / n as f64;
        let sd = (values.iter().map(|v| (v - mean) * (v - mean)).sum::<f64>() / (n - 1) as f64).sqrt();
        let (mut passed, mut failed, mut open) = (0, 0, 0);
        for r in &runs {
            match for_meas(verdicts, r).map(|v| &v.answer) {
                Some(Held::Held) => passed += 1,
                Some(Held::Crossed) => failed += 1,
                Some(Held::NotChecked(_)) => open += 1,
                None => {}
            }
        }
        let mut bins = vec![0; BINS];
        for v in &values {
            let k = if max > min { ((v - min) / (max - min) * BINS as f64) as usize } else { BINS / 2 };
            bins[k.min(BINS - 1)] += 1;
        }
        let unit = runs.first().map_or("", |r| r.m.unit);
        Some(Stat { name: name.to_string(), unit, found: n, missing: runs.len() - n, min, max, mean, sd, passed, failed, open, bins })
    }).collect()
}
