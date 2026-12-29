//! `voltage magnetics inductor|transformer CORES.csv ...` (row 19): the turns, the flux, the room for the wire and the loss of an
//! inductor or a transformer on each core of a table, and which cores fit.
//!
//! The numbers of a core are the ones of its data sheet. The loss of the core is taken from one point of the maker's curves and
//! its two slopes. The resistance of a round wire at high frequency is worked out after Dowell, with the layers as sheets of
//! copper without gaps between the wires.

use std::f64::consts::PI;

use quarter_report::{Answer, Part, Report, Table};

use crate::cmd::{number, verdict};

pub const USAGE: &str = "usage: voltage magnetics inductor CORES.csv --uh L --peak A --rms A --ripple A --khz F --wire MM2 --strand MM --layers N --loss W [--use PERCENT] [--fill SHARE] [--hot C] [--json] [--company NAME] [--to PAGE.html|TABLE.xlsx]... [--force]\n       voltage magnetics transformer CORES.csv --volts V --on-us T --swing one|both [--remanence MT] --ratio N1/N2 --rms A --rms2 A --khz F --wire MM2 --strand MM --layers N --wire2 MM2 --strand2 MM --layers2 N --loss W [--use PERCENT] [--fill SHARE] [--hot C] [...]\n         turns, flux, fill and loss on each core, and which cores fit. --rms of an inductor is its whole current, --ripple is peak to peak, of a triangle that never rests at 0. --volts and --on-us are the most volts on the primary and how long they stand; --swing one is a converter whose flux goes up from the remanence and back (--remanence is then needed, 0 for a core with a gap), both is one that drives the core both ways. --wire is the copper of one turn, --strand the diameter of one of its wires, --layers the layers of the winding. --use is how much of the saturation flux may be used (80), --fill how much of the window may be copper (0.4), --hot the copper in C (100). CORES.csv: Core,AL nH,AL tolerance %,Ae mm2,Bsat mT,Window mm2,Turn mm,Ve mm3,Loss kW/m3,At kHz,At mT,f power,B power,Source. Turn is the mean length of a turn; Loss is one point of the loss curve at the hot temperature, and f power and B power its slopes; Bsat is taken at the hot temperature too. AL is with the gap, and at the peak current; a transformer needs none; exit codes: 0 at least one core fits, 2 could not run, 3 none does, 5 none is known to fit";

struct Core {
    name: String,
    /// nH for one turn squared: the least and the most.
    al: Option<(f64, f64)>,
    ae: f64,
    bsat: f64,
    window: f64,
    turn: f64,
    ve: f64,
    /// kW/m3 at kHz and mT, and the powers of frequency and flux.
    loss: Option<[f64; 5]>,
    source: String,
}

struct Wire {
    area: f64,
    strand: f64,
    layers: f64,
    /// The steady current, and the part that changes, both as RMS.
    steady: f64,
    ac: f64,
}

/// How much more resistance a winding of `m` sheets has than for a steady current, when a sheet is `x` skin depths thick.
pub fn dowell(x: f64, m: f64) -> f64 {
    if x < 1e-2 {
        return 1.;
    }
    let (d, near) = (2. * x, 2. * (m * m - 1.) / 3.);
    x * ((d.sinh() + d.sin()) / (d.cosh() - d.cos()) + near * (x.sinh() - x.sin()) / (x.cosh() + x.cos()))
}

/// Ohm metres of copper at a temperature.
fn copper(hot: f64) -> f64 {
    1.724e-8 * (1. + 0.00393 * (hot - 20.))
}

/// The watts in a winding of `turns`.
fn winding(w: &Wire, turns: f64, turn: f64, khz: f64, rho: f64) -> f64 {
    let ohm = rho * 1e3 * turn * turns / w.area;
    let depth = (rho / (PI * khz * 1e3 * 4e-7 * PI)).sqrt() * 1e3;
    // Strands side by side in a round bundle make as many layers as the root of their number.
    let strands = (w.area / (PI * w.strand * w.strand / 4.)).max(1.);
    let x = (PI / 4.).powf(0.75) * w.strand / depth;
    ohm * (w.steady * w.steady + w.ac * w.ac * dowell(x, w.layers * strands.sqrt()))
}

/// The watts in a core for a flux of `b` mT to each side of its middle.
fn iron(c: &Core, khz: f64, b: f64) -> Option<f64> {
    c.loss.map(|[p, f, at, by_f, by_b]| p * (khz / f).powf(by_f) * (b / at).powf(by_b) * c.ve * 1e-6)
}

/// One way to wind a core.
struct Wound {
    turns: (f64, f64),
    /// The highest flux, and the most that may be used, mT.
    peak: f64,
    most: f64,
    fill: f64,
    copper: f64,
    iron: Option<f64>,
    /// Another thing in words that does not fit.
    off: String,
}

impl Wound {
    /// Yes, no, or not known.
    fn fits(&self, fill: f64, loss: f64) -> Option<bool> {
        let over = |is: f64, most: f64| is > most * (1. + 1e-9);
        if !self.off.is_empty() || over(self.peak, self.most) || over(self.fill, fill) || over(self.copper + self.iron.unwrap_or(0.), loss) {
            return Some(false);
        }
        self.iron.map(|_| true)
    }
}

fn cores(path: &str) -> Result<(Vec<Core>, Vec<u8>), String> {
    let columns = ["core", "al nh", "al tolerance %", "ae mm2", "bsat mt", "window mm2", "turn mm", "ve mm3", "loss kw/m3", "at khz", "at mt", "f power", "b power", "source"];
    let needed = ["core", "ae mm2", "bsat mt", "window mm2", "turn mm", "ve mm3", "source"];
    let t = crate::table::read(path, &columns, &needed)?;
    let mut out: Vec<Core> = vec![];
    for row in &t.rows {
        let name = t.get(row, "core");
        if name.is_empty() || out.iter().any(|c| c.name == name) {
            return Err(format!("{path}: a row has no Core, or {name} has two rows"));
        }
        let above = |c: &str| number(path, name, c, t.get(row, c)).and_then(|v| if v.is_some_and(|v| v <= 0.) { Err(format!("{path}: {name}: {c} has to be above 0")) } else { Ok(v) });
        let there = |c: &str| -> Result<f64, String> { above(c)?.ok_or_else(|| format!("{path}: {name}: {c} is empty")) };
        let al = match (above("al nh")?, number(path, name, "AL tolerance %", t.get(row, "al tolerance %"))?) {
            (None, _) => None,
            (Some(_), None) => return Err(format!("{path}: {name}: AL needs its tolerance")),
            (Some(a), Some(p)) if (0. ..100.).contains(&p) => Some((a * (1. - p / 100.), a * (1. + p / 100.))),
            _ => return Err(format!("{path}: {name}: AL tolerance % is from 0 to below 100")),
        };
        let loss = match (above("loss kw/m3")?, above("at khz")?, above("at mt")?, above("f power")?, above("b power")?) {
            (Some(p), Some(f), Some(b), Some(x), Some(y)) => Some([p, f, b, x, y]),
            _ => None,
        };
        out.push(Core { name: name.into(), al, ae: there("ae mm2")?, bsat: there("bsat mt")?, window: there("window mm2")?, turn: there("turn mm")?, ve: there("ve mm3")?, loss, source: t.get(row, "source").into() });
    }
    Ok((out, t.bytes))
}

pub fn cli(args: impl Iterator<Item = String>) -> i32 {
    crate::cmd::code(run(args))
}

fn run(args: impl Iterator<Item = String>) -> Result<i32, String> {
    const OWN: [&str; 21] = ["--uh", "--peak", "--rms", "--ripple", "--khz", "--wire", "--strand", "--layers", "--loss", "--use", "--fill", "--hot", "--volts", "--on-us", "--swing", "--remanence", "--ratio", "--rms2", "--wire2", "--strand2", "--layers2"];
    let (files, own, opts) = crate::cmd::split(args, USAGE, &OWN)?;
    let [kind, cores_file] = files.as_slice() else { return Err(USAGE.into()) };
    let transformer = match kind.as_str() {
        "inductor" => false,
        "transformer" => true,
        _ => return Err(USAGE.into()),
    };
    // An option of the other kind would be passed over without a word.
    let foreign: &[&str] = if transformer { &["--uh", "--peak", "--ripple"] } else { &["--volts", "--on-us", "--swing", "--remanence", "--ratio", "--rms2", "--wire2", "--strand2", "--layers2"] };
    if let Some(o) = foreign.iter().find(|o| own.contains_key(**o)) {
        return Err(format!("{o} does not go with {kind}"));
    }
    let given = |o: &str| -> Result<Option<f64>, String> {
        own.get(o).map(|v| v.parse::<f64>().ok().filter(|v| v.is_finite() && *v >= 0.).ok_or_else(|| format!("{o} is \"{v}\", and has to be a number of 0 or more"))).transpose()
    };
    let need = |o: &str| -> Result<f64, String> { given(o)?.filter(|v| *v > 0.).ok_or_else(|| format!("{o} is needed, above 0")) };
    let (khz, most_loss) = (need("--khz")?, need("--loss")?);
    let part = given("--use")?.unwrap_or(80.) / 100.;
    let fill = given("--fill")?.unwrap_or(0.4);
    if part <= 0. || part > 1. || fill <= 0. || fill > 0.9 {
        return Err("--use is above 0 and up to 100, --fill above 0 and up to 0.9".into());
    }
    let hot = given("--hot")?.unwrap_or(100.);
    let rho = copper(hot);
    let rms = need("--rms")?;
    let wire = |area: &str, strand: &str, layers: &str, steady: f64, ac: f64| -> Result<Wire, String> {
        let w = Wire { area: need(area)?, strand: need(strand)?, layers: need(layers)?, steady, ac };
        if w.layers < 1. || PI * w.strand * w.strand / 4. > w.area * 1.02 {
            return Err(format!("{layers} is 1 or more, and one wire of {strand} may not have more copper than {area}"));
        }
        Ok(w)
    };
    let (table, bytes) = cores(cores_file)?;
    // The best way to wind each core, or why there is none.
    let mut wound: Vec<(&Core, Result<Wound, String>)> = vec![];
    if transformer {
        let (volts, on, ratio, rms2) = (need("--volts")?, need("--on-us")?, need("--ratio")?, need("--rms2")?);
        if on > 1e3 / khz {
            return Err("--on-us is longer than a period of --khz".into());
        }
        let one = match own.get("--swing").map(String::as_str) {
            Some("one") => true,
            Some("both") => false,
            _ => return Err("--swing is needed: one or both".into()),
        };
        let rest = match (one, given("--remanence")?) {
            (true, Some(r)) => r,
            (true, None) => return Err("--swing one needs --remanence, the flux that stays in the core in mT (0 for a core with a gap)".into()),
            (false, None) => 0.,
            (false, Some(_)) => return Err("--remanence goes with --swing one".into()),
        };
        let first = wire("--wire", "--strand", "--layers", 0., rms)?;
        let second = wire("--wire2", "--strand2", "--layers2", 0., rms2)?;
        for c in &table {
            let mut best: Option<Wound> = None;
            // More turns mean less flux and more copper: from one turn up to a full window, the first that fits.
            let full = (fill * c.window / first.area).floor().clamp(1., 5_000.) as usize;
            for n in 1..=full {
                let n1 = n as f64;
                let n2 = (n1 / ratio).round().max(1.);
                let swing = volts * on / (n1 * c.ae) * 1e3;
                let is = n1 / n2;
                let off = if (is / ratio - 1.).abs() > 0.02 { format!("the ratio is {is:.3}, more than 2 % off") } else { String::new() };
                let w = Wound {
                    turns: (n1, n2),
                    peak: if one { rest + swing } else { swing / 2. },
                    most: part * c.bsat,
                    fill: (n1 * first.area + n2 * second.area) / c.window,
                    copper: winding(&first, n1, c.turn, khz, rho) + winding(&second, n2, c.turn, khz, rho),
                    iron: iron(c, khz, swing / 2.),
                    off,
                };
                let ok = w.fits(fill, most_loss) != Some(false);
                // Until one fits, the one that is least beyond its limits is shown.
                let beyond = |w: &Wound| (w.peak / w.most).max(w.fill / fill).max((w.copper + w.iron.unwrap_or(0.)) / most_loss) + if w.off.is_empty() { 0. } else { 1e3 };
                if ok || best.as_ref().map_or(true, |b| beyond(&w) < beyond(b)) {
                    best = Some(w);
                }
                if ok {
                    break;
                }
            }
            wound.push((c, best.ok_or_else(|| "it has no room for a turn".to_string())));
        }
    } else {
        let (uh, peak, ripple) = (need("--uh")?, need("--peak")?, need("--ripple")?);
        // A triangle of this ripple has an RMS of its height over the root of 12.
        let ac = ripple / 12f64.sqrt();
        if rms > peak * (1. + 1e-9) || ac > rms || ripple > 2. * peak {
            return Err("--rms may not be above --peak, and not below what --ripple alone makes".into());
        }
        let steady = (rms * rms - ac * ac).max(0.).sqrt();
        // A peak that is too low would pass a core that saturates.
        if steady + ripple / 2. > peak * (1. + 1e-3) {
            return Err(format!("--peak is below {:.3} A, which --rms and --ripple alone make", steady + ripple / 2.));
        }
        let w = wire("--wire", "--strand", "--layers", steady, ac)?;
        for c in &table {
            let Some((least, most)) = c.al else {
                wound.push((c, Err("it has no AL".into())));
                continue;
            };
            let n = (uh * 1e3 / least).sqrt();
            // 10.0000001 turns are 10.
            let n = (n - 1e-6).ceil().max(1.);
            // nH times ampere over mm2 is mT. The core with the most AL has the most flux.
            wound.push((c, Ok(Wound {
                turns: (n, 0.),
                peak: most * n * peak / c.ae,
                most: part * c.bsat,
                fill: n * w.area / c.window,
                copper: winding(&w, n, c.turn, khz, rho),
                iron: iron(c, khz, most * n * ripple / 2. / c.ae),
                off: String::new(),
            })));
        }
    }
    let (mut fit, mut open, mut out): (Vec<&str>, Vec<&str>, Vec<&str>) = (vec![], vec![], vec![]);
    let mut rows = vec![];
    let mut more = String::new();
    for (c, w) in &wound {
        let name = c.name.as_str();
        let (words, ok) = match w {
            Err(why) => (why.clone(), None),
            Ok(w) => {
                let turns = if transformer { format!("{} to {} turns", w.turns.0, w.turns.1) } else { format!("{} turns", w.turns.0) };
                let loss = match w.iron {
                    Some(i) => format!("{:.3} W ({:.3} copper, {i:.3} core) of {most_loss}", w.copper + i, w.copper),
                    None => format!("{:.3} W in the copper, and the loss of the core is not known", w.copper),
                };
                let off = if w.off.is_empty() { String::new() } else { format!(", {}", w.off) };
                (format!("{turns}, {:.1} mT of {:.1}, window {:.3} of {fill}, {loss}{off}", w.peak, w.most, w.fill), w.fits(fill, most_loss))
            }
        };
        // Numbers that nobody can look up are a memory.
        let ok = if ok == Some(true) && c.source.is_empty() { None } else { ok };
        let word = match ok { Some(true) => "fits", Some(false) => "does NOT fit", None => "not checked" };
        more += &format!("{name}: {words}: {word}\n");
        rows.push(vec![name.into(), words.into(), word.into(), c.source.as_str().into()]);
        match ok { Some(true) => fit.push(name), Some(false) => out.push(name), None => open.push(name) }
    }
    let list = |v: &[&str]| if v.is_empty() { "none".to_string() } else { v.join(", ") };
    let answer = if !fit.is_empty() {
        Answer::Held
    } else if !open.is_empty() {
        Answer::NotChecked(format!("Something is not known of {}.", open.join(", ")))
    } else {
        Answer::Crossed
    };
    let r = Report {
        title: if transformer { "Choice of a transformer core".into() } else { "Choice of an inductor core".into() },
        company: opts.company.clone(),
        made_by: format!("Voltage {}", env!("CARGO_PKG_VERSION")),
        date: quarter_report::today(),
        summary: format!("Fits: {}. Does not fit: {}. Not known: {}.", list(&fit), list(&out), list(&open)),
        places: vec!["What".into()],
        limits: 1,
        verdicts: vec![verdict("Cores", "at least one fits", if fit.is_empty() { String::new() } else { fit.join(", ") }, answer)],
        parts: vec![Part::Table(Table { title: "Every core".into(), head: ["Core", "Wound", "Answer", "Source"].map(String::from).into(), rows })],
        settings: own.iter().map(|(k, v)| (k.trim_start_matches('-').to_string(), v.clone())).collect(),
        sources: vec![crate::cmd::source(cores_file, &bytes)],
        last_word: "The numbers of a core are the ones that you copied from its data sheet. Not in the loss: the field of a gap in the wire beside it, the harmonics of a current or a flux that is no sine, and what a steady field adds to the loss of a core. Not looked at: leakage, insulation between the windings, and how warm it gets. Wind one and measure it.".into(),
        ..Report::default()
    };
    crate::cmd::finish(&opts, &r, &more)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// For a thin sheet the formula goes over into 1 + (5 m^2 - 1) / 45 x^4, and one thick sheet has x times the resistance.
    #[test]
    fn dowell_has_its_two_ends() {
        for m in [1., 2., 5.] {
            let want = 1. + (5. * m * m - 1.) / 45. * 0.2f64.powi(4);
            assert!((dowell(0.2, m) - want).abs() < 1e-3 * (want - 1.) + 1e-6, "{m}: {}", dowell(0.2, m));
        }
        assert!((dowell(8., 1.) - 8.).abs() < 1e-3);
        assert_eq!(dowell(1e-3, 3.), 1.);
    }

    /// 0.0172 ohm mm2/m at 20 C. 1 m of 1 mm2 at 1 kHz, a wire far thinner than the skin depth: 0.01724 ohm, 10 A: 1.724 W.
    #[test]
    fn a_thin_wire_has_its_plain_resistance() {
        let w = Wire { area: 1., strand: 0.05, layers: 1., steady: 6., ac: 8. };
        let p = winding(&w, 10., 100., 1., copper(20.));
        assert!((p - 1.724).abs() < 1e-3, "{p}");
    }
}
