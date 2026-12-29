//! What a press of Run says: how long it took and how much came out, whether anything changed, the value of a curve at
//! the cursor in an AC run (size and phase, never the DC rest that the wires show in other modes), the −3 dB point,
//! and the plain case where nothing moves because every source only has a small AC signal.

use quarter_schematic::{Item, Sheet};
use quarter_spice::Plot;

use crate::work::Answer;

/// "Done in 12 ms · 201 points", and whether anything is other than before.
pub fn done(before: &Answer, after: &Answer, ms: u128) -> String {
    let points = after.plots.iter().map(|p| p.x.len().max(1)).max().unwrap_or(0);
    let what = if after.faults.is_empty() { format!("{points} points") } else { format!("{} problems", after.faults.len()) };
    let same = same_run(before, after);
    let took = if ms == 0 { "under 1 ms".to_string() } else { format!("{ms} ms") };
    format!("Done in {took} · {what}{}", if same { ". Nothing changed since the last run" } else { "" })
}

/// Whether a run is of small signals over frequency.
pub fn is_ac(p: &Plot) -> bool {
    p.series.iter().any(|s| !s.imag.is_empty())
}

/// The size and phase (degrees) of a curve of an AC run at frequency `f`, between the two nearest points.
pub fn ac_at(p: &Plot, name: &str, f: f64) -> Option<(f64, f64)> {
    let s = p.get(name).filter(|s| !s.imag.is_empty())?;
    if p.x.is_empty() || f < p.x[0] || f > *p.x.last()? {
        return None;
    }
    let i = p.x.partition_point(|x| *x < f).clamp(1, p.x.len() - 1);
    let (a, b) = (p.x[i - 1], p.x[i]);
    let k = if b > a { (f.log10() - a.log10()) / (b.log10() - a.log10()) } else { 0. };
    let (re, im) = (s.values[i - 1] + (s.values[i] - s.values[i - 1]) * k, s.imag[i - 1] + (s.imag[i] - s.imag[i - 1]) * k);
    Some((re.hypot(im), im.atan2(re).to_degrees()))
}

/// The values of a curve of a run in time or a sweep at `x`, between the two nearest points. A sweep of two sources has its
/// curves one after the other: each has its value. A sweep may go down.
pub fn reals_at(p: &Plot, name: &str, x: f64) -> Vec<f64> {
    let Some(s) = p.get(name).filter(|s| s.imag.is_empty()) else { return vec![] };
    if p.x.len() < 2 {
        return vec![];
    }
    let n = if p.curve > 1 && p.curve < p.x.len() { p.curve } else { p.x.len() };
    p.x.chunks(n).zip(s.values.chunks(n)).filter_map(|(xs, ys)| {
        let (first, last) = (*xs.first()?, *xs.last()?);
        if xs.len() < 2 || x < first.min(last) || x > first.max(last) {
            return None;
        }
        let up = last > first;
        let i = xs.partition_point(|v| if up { *v < x } else { *v > x }).clamp(1, xs.len() - 1);
        let (a, b) = (xs[i - 1], xs[i]);
        Some(if a == b { ys[i] } else { ys[i - 1] + (ys[i] - ys[i - 1]) * (x - a) / (b - a) })
    }).collect()
}

/// The first of them.
pub fn real_at(p: &Plot, name: &str, x: f64) -> Option<f64> {
    reals_at(p, name, x).first().copied()
}

/// "5.00 V", or "5.00 V to 15.0 V" where curves differ.
pub fn span_of(values: &[f64], unit: &str, si: impl Fn(f64, &str) -> String) -> Option<String> {
    let (lo, hi) = values.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| (a.min(*v), b.max(*v)));
    (!values.is_empty()).then(|| if si(lo, unit) == si(hi, unit) { si(lo, unit) } else { format!("{} to {}", si(lo, unit), si(hi, unit)) })
}

/// What a wire or a part says beside the curves: at the cursor in a run with an axis (size and phase in AC), and
/// otherwise its value at rest, marked "DC:" so it is never read as the answer of the run.
pub fn label(p: Option<&Plot>, rest: Option<f64>, name: &str, unit: &str, cursor: Option<f64>, si: impl Fn(f64, &str) -> String) -> String {
    let Some(p) = p.filter(|p| p.x.len() > 1) else { return rest.map(|v| si(v, unit)).unwrap_or_default() };
    // Each value says where on its run it was read, as the −3 dB chip does: "0.71 V ∠−45° at 1 kHz", "0.51 V at 5 ms".
    let at = cursor.and_then(|x| {
        let v = if is_ac(p) { ac_at(p, name, x).map(|(m, ph)| format!("{} ∠{ph:.0}°", si(m, unit))) } else { span_of(&reals_at(p, name, x), unit, &si) };
        v.map(|v| format!("{v} at {}", si(x, p.axis_unit)))
    });
    at.or_else(|| rest.map(|v| format!("DC: {}", si(v, unit)))).unwrap_or_default()
}

/// Where the values of a run are read when no cursor is set: in an AC run at the −3 dB point of the first curve shown,
/// or the middle of the axis when it has none; in time and in a sweep at the end, where a run has settled.
pub fn default_at(p: Option<&Plot>, first: &str) -> Option<f64> {
    let p = p.filter(|p| p.x.len() > 1)?;
    if is_ac(p) {
        let (a, b) = (p.x[0].max(f64::MIN_POSITIVE), *p.x.last()?);
        return minus_3db(p, first).or(Some((a * b).sqrt()));
    }
    let n = if p.curve > 1 && p.curve < p.x.len() { p.curve } else { p.x.len() };
    Some(p.x[n - 1])
}

/// What a run is, for the question whether anything changed: its kinds of analysis and its curves.
pub fn same_run(before: &Answer, after: &Answer) -> bool {
    let kinds = |a: &Answer| a.plots.iter().map(|p| p.title).collect::<Vec<_>>();
    !before.plots.is_empty() && kinds(before) == kinds(after) && before.plots == after.plots && before.faults == after.faults
}

/// The -3 dB point of a curve of an AC run: the first frequency at which it is 3 dB under its top, or with a resonance the one at
/// which it is 3 dB under its flat part. None for a resonance whose flat part is not in the sweep.
pub fn minus_3db(p: &Plot, name: &str) -> Option<f64> {
    let s = p.get(name).filter(|s| !s.imag.is_empty())?;
    let db: Vec<f64> = s.values.iter().zip(&s.imag).map(|(re, im)| 20. * re.hypot(*im).max(1e-30).log10()).collect();
    crate::measure::minus_3db(&p.x, &db)
}

/// The sources of a drawing that have only a small AC signal: no DC value other than 0, and no wave in time.
pub fn ac_only(s: &Sheet) -> Vec<(usize, String)> {
    s.items.iter().enumerate().filter_map(|(i, it)| {
        let Item::Part(p) = it else { return None };
        let sym = p.symbol.to_ascii_lowercase();
        if !(sym.ends_with("voltage") || sym.ends_with("current")) {
            return None;
        }
        let v = p.value().to_ascii_lowercase();
        let words: Vec<&str> = v.split(|c: char| c.is_whitespace() || c == '(').filter(|w| !w.is_empty()).collect();
        let wave = words.iter().any(|w| matches!(*w, "sin" | "sine" | "pulse" | "exp" | "sffm" | "pwl"));
        let ac = words.iter().position(|w| *w == "ac")?;
        let dc = words[..ac].iter().filter(|w| **w != "dc").filter_map(|w| quarter_spice::parse_number(w)).next().unwrap_or(0.);
        (!wave && dc == 0.).then(|| (i, p.name().to_string()))
    }).collect()
}

/// Every voltage and current of a run at rest or in time is 0.
pub fn flat(p: &Plot) -> bool {
    !is_ac(p) && !p.series.is_empty() && p.series.iter().all(|s| s.values.iter().all(|v| v.abs() < 1e-12))
}

/// Why everything reads 0, when it is because every source only has a small AC signal, and the first such source.
pub fn nothing_moves(s: &Sheet, a: &Answer) -> Option<(String, usize)> {
    let p = a.plots.iter().rev().find(|p| p.x.len() > 1).or(a.plots.first())?;
    if !a.faults.is_empty() || !flat(p) {
        return None;
    }
    let only = ac_only(s);
    let sources = s.items.iter().filter(|it| matches!(it, Item::Part(p) if { let y = p.symbol.to_ascii_lowercase(); y.ends_with("voltage") || y.ends_with("current") })).count();
    let (i, name) = only.first().cloned()?;
    if only.len() < sources {
        return None;
    }
    let what = if p.x.len() > 1 { "nothing moves in time" } else { "everything rests at 0" };
    Some((format!("{name} only has a small AC signal, so {what}. Give it a sine or a step."), i))
}

/// The value that makes a source a 1 kHz sine of 1 V, and keeps its AC signal for a Bode plot.
pub fn as_sine(value: &str) -> String {
    let low = value.to_ascii_lowercase();
    let ac = low.find("ac").map(|i| value[i..].trim().to_string()).unwrap_or_else(|| "AC 1".into());
    format!("SINE(0 1 1k) {ac}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::work::work;
    use std::sync::atomic::AtomicBool;

    fn rc(source: &str, command: &str) -> Sheet {
        let mut s = crate::samples::SAMPLES.iter().find(|x| x.id == "low-pass").unwrap().sheet();
        for it in &mut s.items {
            match it {
                Item::Part(p) if p.name() == "V1" => p.set("Value", source),
                Item::Text { text, command: true, .. } => *text = command.into(),
                _ => {}
            }
        }
        s
    }

    fn go(s: &Sheet) -> Answer {
        work(s, "t", None, &AtomicBool::new(false))
    }

    #[test]
    fn a_sweep_of_two_sources_says_all_its_curves_and_one_that_goes_down_is_read() {
        let si = |v: f64, u: &str| format!("{v:.0} {u}");
        let plot = |x: Vec<f64>, y: Vec<f64>, curve| Plot { outer: None, title: "DC sweep", axis: "V1".into(), axis_unit: "V", log: false, curve, series: vec![quarter_spice::Series { name: "V(out)".into(), unit: "V", values: y, imag: vec![], inner: false }], x };
        let p = plot(vec![0., 5., 0., 5.], vec![0., 5., 10., 15.], 2);
        assert_eq!(label(Some(&p), Some(0.), "V(out)", "V", default_at(Some(&p), "V(out)"), si), "5 V to 15 V at 5 V");
        let down = plot(vec![5., 0.], vec![10., 0.], 2);
        assert_eq!(label(Some(&down), Some(0.), "V(out)", "V", Some(1.), si), "2 V at 1 V");
    }

    #[test]
    fn an_ac_only_source_in_time_says_why_everything_is_0_and_a_sine_fixes_it() {
        let s = rc("0 AC 1", ".tran 5m");
        let a = go(&s);
        let (said, i) = nothing_moves(&s, &a).expect("all 0 in time");
        assert_eq!(said, "V1 only has a small AC signal, so nothing moves in time. Give it a sine or a step.");
        let Item::Part(p) = &s.items[i] else { panic!() };
        assert_eq!(as_sine(p.value()), "SINE(0 1 1k) AC 1");
        let s = rc(&as_sine(p.value()), ".tran 5m");
        assert!(nothing_moves(&s, &go(&s)).is_none());
        let s = rc("0 AC 1", ".op");
        assert!(nothing_moves(&s, &go(&s)).unwrap().0.contains("everything rests at 0"));
        // A source with a DC value, or a wave, is no AC-only source.
        assert!(ac_only(&rc("5 AC 1", ".op")).is_empty() && ac_only(&rc("DC 0 AC 1 SINE(0 1 1k)", ".op")).is_empty());
        assert_eq!(ac_only(&rc("AC 1", ".op")).len(), 1);
    }

    #[test]
    fn an_ac_run_has_its_value_at_a_frequency_and_its_corner() {
        let s = rc("0 AC 1", ".ac dec 50 10 100k");
        let a = go(&s);
        let p = a.plots.iter().find(|p| is_ac(p)).unwrap();
        let f = minus_3db(p, "V(out)").unwrap();
        // R1 1k and C1 159n: 1 / (2 pi R C) is 1.00 kHz.
        assert!((f / 1000. - 1.).abs() < 0.02, "{f}");
        let (size, phase) = ac_at(p, "V(out)", 1000.).unwrap();
        assert!((size - std::f64::consts::FRAC_1_SQRT_2).abs() < 0.02 && (phase + 45.).abs() < 2., "{size} {phase}");
        assert!(ac_at(p, "V(out)", 1e9).is_none());
        let si = |v: f64, u: &str| format!("{v:.2} {u}");
        assert_eq!(label(Some(p), Some(0.), "V(out)", "V", None, si), "DC: 0.00 V", "no point to read at: the rest, said to be so");
        assert_eq!(label(Some(p), Some(0.), "V(out)", "V", Some(1000.), si), format!("0.71 V ∠{:.0}° at 1000.00 Hz", ac_at(p, "V(out)", 1000.).unwrap().1));
        // Without a cursor, an AC run is read at its corner: never the DC rest of 0 V.
        let at = default_at(Some(p), "V(out)").unwrap();
        assert!((at / 1000. - 1.).abs() < 0.02, "{at}");
        assert!(label(Some(p), Some(0.), "V(out)", "V", Some(at), si).starts_with("0.71 V"));
        assert_eq!(label(None, Some(5.), "V(out)", "V", Some(1000.), si), "5.00 V", "at rest, the value itself");
        let t = rc("SINE(0 1 1k) AC 1", ".tran 5m");
        let a = go(&t);
        let tr = a.plots.iter().find(|p| p.x.len() > 1).unwrap();
        let v = real_at(tr, "V(in)", 0.25e-3).unwrap();
        assert!((v - 1.).abs() < 0.02, "the top of the sine at a quarter period: {v}");
        // In time, without a cursor, at the end of the run, with its time.
        assert_eq!(default_at(Some(tr), "V(out)"), tr.x.last().copied());
        let said = label(Some(tr), Some(0.), "V(in)", "V", default_at(Some(tr), "V(out)"), si);
        assert!(said.contains(" at ") && said.ends_with(" s") && !said.starts_with("DC"), "{said}");
    }

    #[test]
    fn a_press_says_how_long_how_much_and_whether_anything_changed() {
        let s = rc("0 AC 1", ".ac dec 50 10 100k");
        let a = go(&s);
        assert_eq!(done(&Answer::default(), &a, 12), "Done in 12 ms · 201 points");
        assert_eq!(done(&a, &a, 3), "Done in 3 ms · 201 points. Nothing changed since the last run");
        // Another kind of run is a change, also when the window ran it by itself before Run was pressed.
        let t = go(&rc("SINE(0 1 1k) AC 1", ".tran 5m"));
        assert!(!done(&a, &t, 3).contains("Nothing changed"));
        assert!(!same_run(&a, &t) && same_run(&t, &t));
    }

    #[test]
    fn no_example_opens_flat() {
        for x in crate::samples::SAMPLES {
            let s = x.sheet();
            let a = go(&s);
            assert!(a.faults.is_empty(), "{}: {:?}", x.id, a.faults);
            let p = a.plots.iter().rev().find(|p| p.x.len() > 1).or(a.plots.first()).unwrap();
            assert!(!flat(p), "{} opens all 0", x.id);
            // Its time run moves too, where its source has a wave or a DC value.
            let mut t = s.clone();
            let mut timed = false;
            for it in &mut t.items {
                if let Item::Text { text, command: true, .. } = it {
                    if text.starts_with(".ac") {
                        *text = ".tran 5m".into();
                        timed = true;
                    }
                }
            }
            if timed {
                assert!(nothing_moves(&t, &go(&t)).is_none(), "{} in Time is all 0", x.id);
            }
        }
    }
}

/// That a run holds nothing against a limit, and how many limits there are for the drawing. `written` are those on the sheet with
/// the lines that look like one, `beside` is the limits file beside the drawing.
pub fn unheld(file: &str, written: usize, beside: Option<&str>) -> String {
    let of: String = match (written, beside) {
        (0, None) => return "There is no limit in this drawing, so nothing was checked. These are only the numbers of the run.\n".into(),
        (0, Some(b)) => format!("The limits in {b} were"),
        (1, None) => "The limit in this drawing was".into(),
        (n, b) => format!("The {} in this drawing{} were", if n == 1 { "limit".to_string() } else { format!("{n} limits") }, b.map_or(String::new(), |b| format!(" and those in {b}"))),
    };
    format!("{of} not checked here. voltage check {file} does that.\n")
}

/// What a run says in words for a terminal: each single number of noise, Fourier and transfer-function runs, the noise at a
/// few frequencies, and the harmonics. Runs at rest, in time, over frequency and as
/// sweeps are in [`crate::step_run::text`].
pub fn results_text(a: &Answer) -> String {
    use crate::steps::show;
    let mut o = String::new();
    for p in a.plots.iter().filter(|p| p.title != "Operating point") {
        if p.x.len() <= 1 {
            o += &format!("{}\n", p.title);
            for s in &p.series {
                o += &format!("  {} = {}\n", s.name, s.values.first().map_or("-".into(), |v| if v.is_infinite() { format!("infinite {}", s.unit) } else if s.unit == "%" { format!("{v:.4} %") } else { show(*v, s.unit) }));
            }
        } else if p.title == "Noise" {
            o += &format!("Noise, {} points from {} to {}\n", p.x.len(), show(p.x[0], "Hz"), show(p.x[p.x.len() - 1], "Hz"));
            // One line for each power of ten that the run goes through.
            let mut next = 10f64.powf(p.x[0].log10().ceil());
            for (i, f) in p.x.iter().enumerate() {
                if *f >= next * (1. - 1e-9) {
                    o += &format!("  at {}: {}\n", show(*f, "Hz"), p.series.iter().take(2).map(|s| format!("{} {}", s.name, show(s.values[i], s.unit))).collect::<Vec<_>>().join(", "));
                    next *= 10.;
                }
            }
        } else if p.title == "Fourier" {
            o += "Fourier, harmonic by harmonic\n";
            for s in p.series.iter().filter(|s| s.unit == "V") {
                let (norm, phase) = (p.get(&format!("{} normalized", s.name)), p.get(&format!("{} phase", s.name)));
                for (i, h) in p.x.iter().enumerate() {
                    o += &format!("  {} harmonic {h:.0}: {}, {:.4} of the first, {:.1} degrees\n", s.name, show(s.values[i], "V"), norm.map_or(f64::NAN, |n| n.values[i]), phase.map_or(f64::NAN, |n| n.values[i]));
                }
            }
        }
    }
    o
}
