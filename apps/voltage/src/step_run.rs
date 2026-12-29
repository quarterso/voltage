//! `voltage run DRAWING --step R1=500,1k,2k`: a part, a source or the temperature through several values, and what each run
//! gave, in words. The same as the lines `.step` of LTspice in the drawing, which are read too.

use quarter_schematic::Sheet;
use quarter_spice::{Plot, parse_number, step};

use crate::calc::short as show;
use crate::work::Answer;

/// Adds one step to the drawing in memory: `R1=500,1k,2k`, `temp=-40,25,85` or `V1=3,5`. The file is not changed. Gives the
/// line that was added.
pub fn add(sheet: &mut Sheet, written: &str) -> Result<String, String> {
    let (name, list) = written.split_once('=').ok_or_else(|| format!("{written}: write a step as NAME=VALUE,VALUE, such as R1=500,1k,2k or temp=-40,25,85"))?;
    let name = name.trim();
    let values = list.split(',').map(|w| value(w.trim())).collect::<Result<Vec<f64>, String>>()?;
    if values.len() < 2 {
        return Err(format!("{written}: a step needs two values or more"));
    }
    for (i, v) in values.iter().enumerate() {
        if values[..i].contains(v) {
            return Err(format!("{written}: {} stands there twice", crate::desk::spice_number(*v)));
        }
    }
    let line = |what: &str| format!(".step {what} list {}", values.iter().map(|v| format!("{v:e}")).collect::<Vec<_>>().join(" "));
    if ["temp", "temperature"].iter().any(|t| name.eq_ignore_ascii_case(t)) {
        if values.iter().any(|v| *v <= -273.15) {
            return Err(format!("{written}: a temperature in °C is above -273.15"));
        }
        let l = line("temp");
        crate::desk::write_below(sheet, &l);
        return Ok(l);
    }
    let (i, own, now) = sheet.parts().find(|(_, p)| p.name().eq_ignore_ascii_case(name)).map(|(i, p)| (i, p.name().to_string(), p.value().to_string())).ok_or_else(|| format!("There is no part {name} in this drawing. It has: {}", sheet.parts().map(|(_, p)| p.name().to_string()).collect::<Vec<_>>().join(", ")))?;
    if own.starts_with(['V', 'v', 'I', 'i']) {
        // The step turns the DC value. A source with a wave would run each time with the same wave, and look like a result.
        if parse_number(&now).is_none() || now.contains('(') {
            return Err(format!("{own} is {}, not a plain DC value, so its value cannot be stepped here. Write a parameter into its wave and a .step param line in the drawing", if now.is_empty() { "without a value" } else { &now }));
        }
        let l = line(&own);
        crate::desk::write_below(sheet, &l);
        return Ok(l);
    }
    if values.iter().any(|v| *v <= 0.) {
        return Err(format!("{written}: the value of a part is above 0"));
    }
    crate::desk::step_part(sheet, i, Some(&values))
}

/// A value as SPICE writes it. "1M" is a thousandth there and a million to nearly everybody, so it is not taken.
fn value(w: &str) -> Result<f64, String> {
    let digits = w.trim_start_matches(['-', '+']).trim_start_matches(|c: char| c.is_ascii_digit() || c == '.');
    if digits.starts_with('M') && !digits.to_ascii_lowercase().starts_with("meg") {
        return Err(format!("{w}: SPICE reads M as a thousandth. Write 1Meg for a million or 1m for a thousandth"));
    }
    parse_number(w).filter(|v| v.is_finite()).ok_or_else(|| format!("\"{w}\" is not a number"))
}

/// A net that nobody named: n001.
fn nameless(curve: &str) -> bool {
    let n = curve.trim_start_matches("V(").trim_end_matches(')');
    n.len() > 1 && n.starts_with(['n', 'N']) && n[1..].chars().all(|c| c.is_ascii_digit())
}

/// What each run of a stepped drawing gave: the voltages at rest, the curves, and every `.meas`. The same of a drawing that runs
/// once, without the labels.
pub fn text(a: &Answer) -> String {
    let (levels, _, _) = step::read(&a.netlist);
    let Some(rest) = a.plots.iter().find(|p| p.title == "Steps at rest") else { return once(a) };
    let mut labels: Vec<String> = step::runs(&levels).into_iter().map(|r| r.label).collect();
    if labels.len() != rest.x.len() {
        // Random runs and corners stand in no line of the drawing.
        labels = rest.x.iter().map(|x| format!("{}={x}", rest.axis)).collect();
    }
    let volts: Vec<&quarter_spice::Series> = rest.series.iter().filter(|s| s.name.starts_with("V(")).collect();
    let any = volts.iter().any(|s| !nameless(&s.name));
    let mut o = format!("{} runs. At rest:\n", rest.x.len());
    for (i, l) in labels.iter().enumerate() {
        let row: Vec<String> = volts.iter().filter(|s| !any || !nameless(&s.name)).map(|s| format!("{} = {}", s.name, s.values.get(i).filter(|v| v.is_finite()).map_or("not worked out".into(), |v| show(*v, s.unit)))).collect();
        o += &format!("  [{l}] {}\n", row.join(", "));
    }
    for p in a.plots.iter().filter(|p| p.x.len() > 1 && p.title != "Steps at rest" && p.title != "Noise" && p.title != "Fourier") {
        o += &curves(a, p);
    }
    // Every run with one answer: the thing that was turned has no say in this circuit, and a reader should not have to see it.
    let still = |p: &Plot| {
        let mut one: std::collections::HashMap<String, (&Plot, &quarter_spice::Series)> = Default::default();
        a.curves_of(p).into_iter().all(|(n, p, s)| { let (q, f) = *one.entry(n.split(" [").next().unwrap_or_default().to_string()).or_insert((p, s)); q.x == p.x && f.values == s.values && f.imag == s.imag })
    };
    if rest.x.len() > 1 && rest.series.iter().all(|s| s.values.windows(2).all(|w| w[0] == w[1])) && a.plots.iter().filter(|p| p.x.len() > 1 && p.title != "Steps at rest").all(still) {
        o += &format!("Every run gave the same numbers: nothing in this circuit depends on {}.\n", levels.iter().map(|l| l.what.name().to_string()).collect::<Vec<_>>().join(" or "));
    }
    o + &meas(a)
}

/// One run: the voltages at rest, what each curve did, and every `.meas`.
fn once(a: &Answer) -> String {
    let mut o = String::new();
    let volts: Vec<&quarter_spice::Series> = a.plots.iter().filter(|p| p.title == "Operating point").flat_map(|p| &p.series).filter(|s| s.name.starts_with("V(") && !s.inner).collect();
    let any = volts.iter().any(|s| !nameless(&s.name));
    if !volts.is_empty() {
        o += "At rest:\n";
    }
    for s in volts.iter().filter(|s| !any || !nameless(&s.name)) {
        o += &format!("  {} = {}\n", s.name, s.values.first().filter(|v| v.is_finite()).map_or("not worked out".into(), |v| show(*v, s.unit)));
    }
    for p in a.plots.iter().filter(|p| p.x.len() > 1 && p.title != "Noise" && p.title != "Fourier") {
        o += &curves(a, p);
    }
    o + &meas(a)
}

fn curves(a: &Answer, p: &Plot) -> String {
    let name = |s: &str| s.split(" [").next().unwrap_or_default().to_string();
    // On the points of each run: the highest of a short pulse may fall between those that are drawn.
    let volts: Vec<(String, &Plot, &quarter_spice::Series)> = a.curves_of(p).into_iter().filter(|(n, _, s)| n.starts_with("V(") && !s.inner).collect();
    let any = volts.iter().any(|(n, ..)| !nameless(&name(n)));
    let mut o = format!("{}, {} to {}:\n", p.title, show(p.x[0], p.axis_unit), show(p.x[p.x.len() - 1], p.axis_unit));
    for (called, p, s) in volts.into_iter().filter(|(n, ..)| !any || !nameless(&name(n))) {
        if s.imag.is_empty() {
            let (lo, hi) = s.values.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| (a.min(*v), b.max(*v)));
            o += &format!("  {called}: {} to {}, at the end {}\n", show(lo, s.unit), show(hi, s.unit), show(*s.values.last().unwrap_or(&f64::NAN), s.unit));
        } else {
            let db: Vec<f64> = s.values.iter().zip(&s.imag).map(|(a, b)| 20. * a.hypot(*b).log10()).collect();
            // 0. so that a gain of one is not "-0.00 dB".
            let top = (db.iter().copied().fold(f64::NEG_INFINITY, f64::max) * 100.).round() / 100. + 0.;
            // A supply has no small signal: its gain is no number.
            if top == f64::NEG_INFINITY {
                o += &format!("  {called}: no signal\n");
                continue;
            }
            // The window writes a minus sign, the command line a hyphen.
            let at = crate::measure::corner_words(&p.x, &db);
            o += &format!("  {called}: at most {top:.2} dB, {}\n", if at.is_empty() { "no -3 dB point in this range".to_string() } else { {
                // The same words once, with all their places.
                let mut said: Vec<(&str, Vec<String>)> = vec![];
                for (what, f) in &at {
                    match said.last_mut().filter(|s| s.0 == *what) {
                        Some(s) => s.1.push(show(*f, "Hz")),
                        None => said.push((*what, vec![show(*f, "Hz")])),
                    }
                }
                said.iter().map(|(what, f)| format!("{} {}", what.replace('−', "-"), f.join(" and "))).collect::<Vec<_>>().join(", ")
            } });
        }
    }
    o
}

fn meas(a: &Answer) -> String {
    let none = |why: &Option<String>| why.as_ref().map_or("not found".to_string(), |w| format!("not found ({})", w.trim_end_matches('.')));
    a.meas.iter().map(|m| format!("  {}{} = {}\n", m.m.name, m.step.as_ref().map_or(String::new(), |s| format!(" [{s}]")), m.m.value.map_or_else(|| none(&m.m.why), |v| show(v, m.m.unit)))).collect()
}
