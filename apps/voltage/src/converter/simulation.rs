//! A drawing of the converter beside its measurements: `ripple <= 50 mV sim vpp` puts what the `.meas` line `vpp` of the
//! drawing gives beside the measured ripple, with the gap between them. The gap is shown and not judged: how near a
//! simulation has to come is for the engineer.

use std::path::Path;
use std::sync::atomic::AtomicBool;

use quarter_schematic::Sheet;

use super::spec::Want;
use crate::work::{work, MeasRow};

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Drawing {
    pub meas: Vec<MeasRow>,
    /// What the simulator doubts.
    pub notes: Vec<String>,
}

/// Works the drawing out. `folder` is where its commands may read models.
pub fn read(bytes: &[u8], folder: &Path, name: &str) -> Result<Drawing, String> {
    if !name.to_lowercase().ends_with(".asc") {
        return Err("a simulation is read from a drawing, a file that ends with .asc".into());
    }
    if let Some(why) = crate::work::cut_off(bytes) {
        return Err(why.into());
    }
    let a = work(&Sheet::read(bytes)?, name, Some(folder), &AtomicBool::new(false));
    if let Some(f) = a.faults.first() {
        return Err(format!("the drawing was not worked out: {}", f.text.trim_end_matches('.')));
    }
    Ok(Drawing { meas: a.meas, notes: a.doubts.into_iter().map(|d| d.text).collect() })
}

/// What the drawing gives for a line, in the unit of its limit. A `.meas` without a unit, as a PARAM can be, is taken in
/// that unit: an efficiency in percent.
pub fn value(w: &Want, meas: &str, d: &Drawing) -> Result<f64, String> {
    let all: Vec<&MeasRow> = d.meas.iter().filter(|r| r.m.name.eq_ignore_ascii_case(meas)).collect();
    let r = match all[..] {
        [r] => r,
        [] => return Err(format!("the drawing has no .meas called {meas}")),
        _ => return Err(format!("{meas} has {} values, one for each step of the drawing, so it is not known which one is meant", all.len())),
    };
    let v = r.m.value.filter(|v| v.is_finite()).ok_or_else(|| format!("{meas} gave no number: {}", r.m.why.as_deref().unwrap_or("not found")))?;
    if r.m.unit.is_empty() || r.m.unit == w.unit { Ok(v) } else { Err(format!("{meas} is in {}, and the limit is in {}", r.m.unit, w.unit)) }
}
