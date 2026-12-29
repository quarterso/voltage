//! `voltage compensate PLANT.csv --crossover 10k --margin 60`: the parts around an error amplifier that close the loop of a
//! regulator at one frequency with one phase margin, and the loop worked out again with the parts that can be bought.
//!
//! The plant is everything from the output of the error amplifier to the output of the regulator, the modulator included, as a
//! sweep in dB and degrees (measured, or from an .ac run of a drawing). The amplifier inverts: R1 from the output of the
//! regulator to its minus input, and around it one of three networks. With s = j 2π f and G the gain that is missing:
//!
//! Type I: C1 alone. Type II: R2 and C1 in series, C2 beside them. Type III: also R3 and C3 in series beside R1.
//! H = Zf / Zi, Zf = 1 / (s C2 + 1 / (R2 + 1 / (s C1))), Zi = 1 / (1 / R1 + 1 / (R3 + 1 / (s C3)))
//!
//! The zeros and poles lie K below and above the crossover: the boost is 2 · atan(√K') - 90° for each pair, so a type II has
//! K = tan(boost / 2 + 45°) and a type III, with two pairs, K = tan²(boost / 4 + 45°). This is the K factor method, known as
//! Dean Venable's; his paper was not opened, and the equations are worked out from the circuit here. The network and its poles
//! and zeros agree with SLVA662 of Texas Instruments, equations 5 to 10 and 29 to 40, which was opened.
//! The boost goes to about 70° with a type II and to 150° with a type III; beyond that K, and with it the noise at the
//! switching frequency, grows without bound, and it is refused.

use std::f64::consts::PI;
use std::sync::atomic::AtomicBool;

use quarter_report::text;
use serde_json::json;

use crate::calc::{nearest, short};
use crate::converter::gain::{self, Sweep, margins};
use crate::converter::spec::Phase;

pub const USAGE: &str = "usage: voltage compensate PLANT.csv|DRAWING.asc --crossover 10k --margin 60 [--r1 10k] [--gbw 10M --bottom 3.3k|none] [--least 45] [--parts 1,10] [--from V(ctrl) --node V(out)] [--json]\n         the parts around an error amplifier (type I, II or III) for a crossover and a phase margin. The plant is from the output of the error amplifier to the output of the regulator: Frequency (Hz), Gain (dB), Phase (deg), with 0 deg where the output follows. Of a drawing, its .ac run from one net to another. --gbw is the gain-bandwidth of the amplifier and --bottom the resistor from its minus input to ground; --least is the margin that has to be left with every part at its worst (--parts 1,10: resistors 1 %, capacitors 10 %); exit 0 held, 3 not, 5 not checked, 2 refused";

type Complex = (f64, f64);
fn mul(a: Complex, b: Complex) -> Complex { (a.0 * b.0 - a.1 * b.1, a.0 * b.1 + a.1 * b.0) }
fn inv(a: Complex) -> Complex { let d = a.0 * a.0 + a.1 * a.1; (a.0 / d, -a.1 / d) }
fn add(a: Complex, b: Complex) -> Complex { (a.0 + b.0, a.1 + b.1) }

/// The parts, in ohms and farads. None is not there.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Parts {
    pub r1: f64,
    pub r2: Option<f64>,
    pub c1: f64,
    pub c2: Option<f64>,
    pub r3c3: Option<(f64, f64)>,
}

/// The amplifier: its gain-bandwidth, and the resistor from the minus input to ground.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Amp {
    pub gbw: f64,
    pub bottom: Option<f64>,
}

impl Parts {
    pub fn kind(&self) -> &'static str {
        match (self.r2, self.r3c3) { (None, _) => "I", (_, None) => "II", _ => "III" }
    }

    /// From the output of the regulator to that of the amplifier, without the minus sign.
    fn gain(&self, f: f64, amp: Option<Amp>) -> Complex {
        let w = 2. * PI * f;
        let c1 = (0., -1. / (w * self.c1));
        let branch = inv(add((self.r2.unwrap_or(0.), 0.), c1));
        let zf = inv(add(branch, (0., self.c2.map_or(0., |c| w * c))));
        let yi = add((1. / self.r1, 0.), self.r3c3.map_or((0., 0.), |(r, c)| inv((r, -1. / (w * c)))));
        let h = mul(zf, yi);
        let Some(a) = amp else { return h };
        // An amplifier of one pole: A = GBW / (j f). H / (1 + (1 + Zf · (Yi + 1 / bottom)) / A)
        let noise = add((1., 0.), mul(zf, add(yi, (a.bottom.map_or(0., |b| 1. / b), 0.))));
        mul(h, inv(add((1., 0.), mul(noise, (0., f / a.gbw)))))
    }

    /// Each of them at both ends of its tolerance, in every combination.
    fn corners(&self, r: f64, c: f64) -> Vec<Parts> {
        let ends = |v: f64, t: f64| [v * (1. - t), v * (1. + t)];
        let maybe = |v: Option<f64>, t: f64| v.map_or(vec![None], |v| ends(v, t).map(Some).to_vec());
        let mut out = vec![];
        for r1 in ends(self.r1, r) {
            for r2 in maybe(self.r2, r) {
                for c1 in ends(self.c1, c) {
                    for c2 in maybe(self.c2, c) {
                        match self.r3c3 {
                            None => out.push(Parts { r1, r2, c1, c2, r3c3: None }),
                            Some((r3, c3)) => ends(r3, r).into_iter().for_each(|r3| ends(c3, c).into_iter().for_each(|c3| out.push(Parts { r1, r2, c1, c2, r3c3: Some((r3, c3)) }))),
                        }
                    }
                }
            }
        }
        out
    }

    fn bought(&self) -> Parts {
        let (r, c) = (|v: f64| nearest(v, 96), |v: f64| nearest(v, 12));
        Parts { r1: r(self.r1), r2: self.r2.map(r), c1: c(self.c1), c2: self.c2.map(c), r3c3: self.r3c3.map(|(a, b)| (r(a), c(b))) }
    }

    fn list(&self) -> Vec<(&'static str, f64, &'static str)> {
        let r3 = self.r3c3;
        [Some(("R1", self.r1, "Ω")), self.r2.map(|v| ("R2", v, "Ω")), r3.map(|v| ("R3", v.0, "Ω")), Some(("C1", self.c1, "F")), self.c2.map(|v| ("C2", v, "F")), r3.map(|v| ("C3", v.1, "F"))].into_iter().flatten().collect()
    }
}

/// The parts that close the loop at `f`, where the plant has a gain of `db` and a phase of `phase` degrees.
pub fn parts(f: f64, db: f64, phase: f64, margin: f64, r1: f64) -> Result<Parts, String> {
    let boost = margin - 90. - phase;
    // What the network has to give at the crossover.
    let g = 10f64.powf(-db / 20.);
    let w = 2. * PI * f;
    if boost <= 1e-9 {
        return Ok(Parts { r1, c1: 1. / (w * g * r1), ..Parts::default() });
    }
    if boost <= 70. {
        let k = (boost / 2. + 45.).to_radians().tan();
        let c2 = 1. / (w * g * k * r1);
        let c1 = c2 * (k * k - 1.);
        return Ok(Parts { r1, r2: Some(k / (w * c1)), c1, c2: Some(c2), r3c3: None });
    }
    if boost <= 150. {
        let k = (boost / 4. + 45.).to_radians().tan().powi(2);
        let c2 = 1. / (w * g * r1);
        let c1 = c2 * (k - 1.);
        let r3 = r1 / (k - 1.);
        return Ok(Parts { r1, r2: Some(k.sqrt() / (w * c1)), c1, c2: Some(c2), r3c3: Some((r3, 1. / (w * k.sqrt() * r3))) });
    }
    Err(format!("the plant has a phase of {} at {}, so {} of boost are needed for that margin, and a type III gives 150° at the most. Cross over at a lower frequency, or ask for less margin", text(phase, "°"), text(f, "Hz"), text(boost, "°")))
}

/// The loop: the plant with the network, over the whole sweep.
fn whole(plant: &Sweep, p: &Parts, amp: Option<Amp>) -> Sweep {
    let h: Vec<Complex> = plant.hertz.iter().map(|f| p.gain(*f, amp)).collect();
    Sweep {
        hertz: plant.hertz.clone(),
        gain: plant.gain.iter().zip(&h).map(|(g, h)| g + 20. * h.0.hypot(h.1).log10()).collect(),
        phase: plant.phase.iter().zip(&h).map(|(p, h)| p + h.1.atan2(h.0).to_degrees()).collect(),
        ..Sweep::default()
    }
}

/// The plant at one frequency, on a straight line over the logarithm of the frequency.
fn at(s: &Sweep, f: f64) -> Result<(f64, f64), String> {
    let n = s.hertz.len();
    if f < s.hertz[0] || f > s.hertz[n - 1] {
        return Err(format!("the sweep goes from {} to {}, and the crossover of {} is not in it", text(s.hertz[0], "Hz"), text(s.hertz[n - 1], "Hz"), text(f, "Hz")));
    }
    let i = s.hertz.partition_point(|h| *h <= f).clamp(1, n - 1);
    let part = (f / s.hertz[i - 1]).ln() / (s.hertz[i] / s.hertz[i - 1]).ln();
    Ok((s.gain[i - 1] + (s.gain[i] - s.gain[i - 1]) * part, s.phase[i - 1] + (s.phase[i] - s.phase[i - 1]) * part))
}

/// Follows the phase, and refuses a sweep that is not that of a plant: one that starts upside down, or jumps.
fn plant(mut s: Sweep) -> Result<Sweep, String> {
    s.phase = crate::measure::unwrap(&s.phase);
    let turns = ((s.phase[0] + 180.) / 360.).floor() * 360.;
    s.phase.iter_mut().for_each(|p| *p -= turns);
    if s.phase[0].abs() > 100. {
        return Err(format!("the phase starts at {} and not near 0°. Give the plant alone, from the output of the error amplifier to the output, where the output follows at low frequency. A loop gain with the amplifier in it, or a plant that inverts, is not that", text(s.phase[0], "°")));
    }
    if let Some(i) = (1..s.phase.len()).find(|i| (s.phase[*i] - s.phase[i - 1]).abs() > 90.) {
        return Err(format!("between {} and {} the phase turns by more than 90°, and nobody can say which way. Sweep with more points", text(s.hertz[i - 1], "Hz"), text(s.hertz[i], "Hz")));
    }
    Ok(s)
}

/// The plant from an .ac run of a drawing: one net over the other.
fn of_drawing(file: &std::path::Path, from: &str, node: &str) -> Result<Sweep, String> {
    let bytes = quarter_report::read_file(file, crate::csv::LARGEST_CAPTURE).map_err(|e| e.to_string())?;
    if let Some(why) = crate::work::cut_off(&bytes) {
        return Err(why.into());
    }
    let sheet = quarter_schematic::Sheet::read(&bytes)?;
    let a = crate::work::work(&sheet, "plant", file.parent(), &AtomicBool::new(false));
    if let Some(f) = a.faults.first() {
        return Err(f.text.clone());
    }
    let p = match a.plots.iter().filter(|p| p.x.len() > 1 && p.axis_unit == "Hz" && p.series.iter().any(|s| !s.imag.is_empty())).collect::<Vec<_>>()[..] {
        [p] => p,
        _ => return Err("the drawing needs one .ac run".into()),
    };
    if p.series.iter().any(|s| s.name.contains(" [")) {
        return Err("the drawing has a .step, and one plant is needed. Take the line out".into());
    }
    let of = |n: &str| p.series.iter().find(|s| s.name.eq_ignore_ascii_case(n) || s.name.eq_ignore_ascii_case(&format!("V({n})"))).ok_or_else(|| format!("the run has no {n}"));
    let (a, b) = (of(from)?, of(node)?);
    let mut out = Sweep::default();
    for i in 0..p.x.len() {
        let h = mul((b.values[i], b.imag[i]), inv((a.values[i], a.imag[i])));
        out.hertz.push(p.x[i]);
        out.gain.push(20. * h.0.hypot(h.1).log10());
        out.phase.push(h.1.atan2(h.0).to_degrees());
    }
    if out.gain.iter().chain(&out.phase).any(|v| !v.is_finite()) {
        return Err(format!("{from} or {node} is 0 at some frequency, so there is no gain between them"));
    }
    Ok(out)
}

fn command(mut args: impl Iterator<Item = String>) -> Result<i32, String> {
    let mut file = None::<String>;
    let (mut crossover, mut margin, mut r1, mut gbw, mut bottom, mut least) = (None, None, 10e3, None, None::<Option<f64>>, None);
    let (mut from, mut node, mut parts_tol, mut as_json) = (None, None, (0.01, 0.1), false);
    // "1M" is a million here, as in the calculators.
    let number = |a: &str, t: &str| crate::lab::number(t).filter(|v| v.is_finite() && *v > 0.).ok_or_else(|| format!("{a} {t}: that is not a number above 0"));
    while let Some(a) = args.next() {
        if a == "--json" {
            as_json = true;
            continue;
        }
        if !a.starts_with("--") {
            if file.replace(a.clone()).is_some() {
                return Err(format!("\"{a}\" is one file too many. {USAGE}"));
            }
            continue;
        }
        let t = crate::cmd::next(&a, &mut args)?;
        match a.as_str() {
            "--crossover" => crossover = Some(number(&a, t.trim_end_matches("Hz"))?),
            "--margin" => margin = Some(number(&a, t.trim_end_matches('°'))?),
            "--least" => least = Some(number(&a, t.trim_end_matches('°'))?),
            "--r1" => r1 = number(&a, &t)?,
            "--gbw" => gbw = Some(number(&a, t.trim_end_matches("Hz"))?),
            "--bottom" => bottom = Some(if t.eq_ignore_ascii_case("none") { None } else { Some(number(&a, &t)?) }),
            "--from" => from = Some(t),
            "--node" => node = Some(t),
            "--parts" => {
                let (r, c) = t.split_once(',').ok_or("--parts is the tolerance of the resistors and of the capacitors in percent, such as 1,10")?;
                let one = |t: &str| t.trim().trim_end_matches('%').trim().parse::<f64>().ok().filter(|v| (0. ..=50.).contains(v)).map(|v| v / 100.).ok_or_else(|| format!("--parts {t}: that is not from 0 to 50 %"));
                parts_tol = (one(r)?, one(c)?);
            }
            _ => return Err(format!("\"{a}\" is not known here. {USAGE}")),
        }
    }
    let file = file.ok_or(USAGE)?;
    let (f, want) = (crossover.ok_or(USAGE)?, margin.ok_or(USAGE)?);
    if !(10. ..=120.).contains(&want) {
        return Err("a phase margin to aim at is from 10° to 120°".into());
    }
    let path = std::path::absolute(&file).unwrap_or_else(|_| file.clone().into());
    let raw = if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("asc")) {
        let (Some(from), Some(node)) = (&from, &node) else { return Err("of a drawing, name the net that the error amplifier drives and the output: --from V(ctrl) --node V(out)".into()) };
        of_drawing(&path, from, node)
    } else {
        quarter_report::read_file(&path, crate::csv::LARGEST_CAPTURE).map_err(|e| e.to_string()).and_then(|b| gain::read(&b, &file)).and_then(|s| if s.says_margin { Err("its phase is called a margin. The plant alone is needed, with the phase as it is".into()) } else { Ok(s) })
    };
    let plant = raw.and_then(plant).map_err(|e| format!("{file}: {e}"))?;
    let (db, phase) = at(&plant, f)?;
    let exact = parts(f, db, phase, want, r1)?;
    let real = exact.bought();
    let amp = gbw.map(|gbw| Amp { gbw, bottom: bottom.flatten() });
    let m = margins(&whole(&plant, &real, amp), Phase::Raw);
    let all: Vec<Result<(f64, f64), String>> = real.corners(parts_tol.0, parts_tol.1).iter().map(|p| margins(&whole(&plant, p, amp), Phase::Raw).phase).collect();
    let worst = all.iter().try_fold((f64::INFINITY, f64::INFINITY, 0f64), |w, r| r.as_ref().map(|(f, m)| (w.0.min(*m), w.1.min(*f), w.2.max(*f))));
    let mut open = vec![];
    if amp.is_none() { open.push("the gain-bandwidth of the amplifier is not known (--gbw), and it takes phase away".to_string()) }
    if amp.is_some() && bottom.is_none() { open.push("the resistor from its minus input to ground is not known (--bottom, or none)".into()) }
    if least.is_none() { open.push("the margin that has to be left was not given (--least)".into()) }
    if let Some(c) = &plant.cut { open.push(c.trim_end_matches('.').to_string()) }
    if !plant.left.is_empty() { open.push(format!("{} rows of the sweep have no number", plant.left.len())) }
    if let Err(e) = &worst { open.push(e.trim_end_matches('.').to_string()) }
    // A loop without margin fails whatever else is not known: what is missing only takes more away.
    let (word, code) = match (&worst, least) {
        (Ok(w), l) if w.0 < l.unwrap_or(0.) => ("FAIL", 3),
        _ if !open.is_empty() => ("Not checked", 5),
        _ => ("PASS", 0),
    };
    let why = if code == 5 { open.join("; ") } else { String::new() };
    const NOT: &str = "Not in it: how the plant itself changes with the input voltage, the load, the temperature and its parts (sweep it at each and run this again), a second pole of the amplifier, its finite gain at low frequency, and the ripple of the switching frequency at the amplifier. Measure the loop on the board.";
    if as_json {
        let list = |p: &Parts| p.list().into_iter().map(|(n, v, _)| (n.to_string(), json!(v))).collect::<serde_json::Map<_, _>>();
        println!("{:#}", json!({"verdict": word, "why": why, "exit_code": code, "type": real.kind(), "plant_db": db, "plant_phase_deg": phase, "boost_deg": want - 90. - phase, "exact": list(&exact), "parts": list(&real), "crossover_hz": m.phase.as_ref().ok().map(|x| x.0), "phase_margin_deg": m.phase.as_ref().ok().map(|x| x.1), "gain_margin_db": m.gain.as_ref().ok().map(|x| x.1), "worst_phase_margin_deg": worst.as_ref().ok().map(|w| w.0), "crossover_from_hz": worst.as_ref().ok().map(|w| w.1), "crossover_to_hz": worst.as_ref().ok().map(|w| w.2), "least_deg": least, "not_in_it": NOT}));
        return Ok(code);
    }
    println!("{word}{}", if why.is_empty() { String::new() } else { format!(": {why}") });
    println!("The plant at {}: {db:.2} dB, {phase:.1}°. The network has to give {:.2} dB and {:.1}° of boost: type {}.", short(f, "Hz"), -db, want - 90. - phase, real.kind());
    for ((n, v, u), (_, e, _)) in real.list().into_iter().zip(exact.list()) {
        let place = match (n, real.kind()) { ("R1", _) => "from the output to the minus input", ("R2", _) => "in series with C1", ("C1", "I") => "from the minus input to the output of the amplifier", ("C1", _) => "with R2 from the minus input to the output of the amplifier", ("C2", _) => "beside R2 and C1", ("R3", _) => "in series with C3", _ => "with R3 beside R1" };
        println!("  {n} = {}, {place} (worked out {})", short(v, u), short(e, u));
    }
    match &m.phase {
        Ok((f, pm)) => println!("With these parts: crossover {}, phase margin {pm:.1}°, gain margin {}.", short(*f, "Hz"), m.gain.as_ref().map_or_else(|e| format!("not known ({})", e.trim_end_matches('.')), |g| format!("{:.1} dB", g.1))),
        Err(e) => println!("With these parts: {e}"),
    }
    if let Ok(w) = &worst {
        println!("Resistors ±{} %, capacitors ±{} %, every corner: phase margin at least {:.1}°{}, crossover {} to {}.", (parts_tol.0 * 1e4).round() / 1e2, (parts_tol.1 * 1e4).round() / 1e2, w.0, least.map_or(String::new(), |l| format!(" of the {l}° that have to be left")), short(w.1, "Hz"), short(w.2, "Hz"));
    }
    plant.notes.iter().for_each(|n| println!("{n}"));
    println!("{NOT}");
    Ok(code)
}

pub fn cli(args: impl Iterator<Item = String>) -> i32 {
    crate::cmd::code(command(args))
}
