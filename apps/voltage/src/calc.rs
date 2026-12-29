//! The sums that are done every day: dividers, filters, supplies, traces, batteries. Each says what it was worked out
//! with, takes parts that can be bought, and says when something gets too hot.
//!
//! The larger ones have files of their own: [`filter`] (active filters), [`analog`] (op amps, noise, converters, picking a
//! resistor), [`power`] (rails, mains supplies, inductors) and [`board`] (spacing, striplines, pairs, termination). [`cli`]
//! is `voltage calc`.

pub mod analog;
pub mod board;
pub mod cli;
pub mod filter;
pub mod power;

mod rf;

/// A number that is asked for.
pub struct Field {
    pub name: &'static str,
    pub unit: &'static str,
    /// What stands there at first.
    pub at: f64,
    /// The words to choose from. The number is then the place in this list, from 1. Empty for a plain number.
    pub pick: &'static [&'static str],
    /// Nothing is a number here too: an offset of 0 V.
    pub zero: bool,
    /// Asked for only when the choice at this place has this number.
    pub only: Option<(usize, usize)>,
}

/// What a limit came to. It is never left to a reader to find out from a number that it was not held.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Pass,
    Fail,
    NotChecked,
}

impl Verdict {
    pub fn words(self) -> &'static str {
        match self {
            Verdict::Pass => "PASS",
            Verdict::Fail => "FAIL",
            Verdict::NotChecked => "Not checked",
        }
    }
}

/// A number that comes out.
#[derive(Debug, Clone, PartialEq)]
pub struct Out {
    pub name: &'static str,
    pub value: f64,
    pub unit: &'static str,
    /// The one that was asked for, and not only a step to it.
    pub main: bool,
    /// What to think of it, when there is something to say.
    pub note: Option<String>,
    /// Set when this number was held against a limit.
    pub verdict: Option<Verdict>,
}

impl Out {
    /// The note, with the verdict before it.
    pub fn says(&self) -> Option<String> {
        match (self.verdict, &self.note) {
            (Some(v), Some(n)) => Some(format!("{}: {n}", v.words())),
            (Some(v), None) => Some(v.words().into()),
            (None, n) => n.clone(),
        }
    }
}

pub struct Calc {
    pub id: &'static str,
    pub title: &'static str,
    pub group: &'static str,
    /// Words that find it too.
    pub also: &'static str,
    pub fields: &'static [Field],
    /// What it is worked out with, as it stands in a book.
    pub how: &'static str,
    pub work: fn(&[f64]) -> Result<Vec<Out>, String>,
}

const fn f(name: &'static str, unit: &'static str, at: f64) -> Field {
    Field { name, unit, at, pick: &[], zero: false, only: None }
}

/// A number that may be nothing, and never less.
const fn z(name: &'static str, unit: &'static str, at: f64) -> Field {
    Field { zero: true, ..f(name, unit, at) }
}

/// A choice of words, with the first one chosen.
const fn pick(name: &'static str, pick: &'static [&'static str]) -> Field {
    Field { pick, ..f(name, "", 1.) }
}

/// A field that is asked for only when the choice at a place has a number.
const fn only(field: Field, place: usize, is: usize) -> Field {
    Field { only: Some((place, is)), ..field }
}

fn main(name: &'static str, value: f64, unit: &'static str) -> Out {
    Out { name, value, unit, main: true, note: None, verdict: None }
}

fn out(name: &'static str, value: f64, unit: &'static str) -> Out {
    Out { name, value, unit, main: false, note: None, verdict: None }
}

fn note(o: Out, text: impl Into<String>) -> Out {
    Out { note: Some(text.into()), ..o }
}

/// Whether a number keeps to the most that is allowed. Every limit is held by this: on its edge is inside, and a part in a
/// billion is the dust of the sums and no difference.
fn within(value: f64, most: f64) -> bool {
    value <= most + 1e-9 * value.abs().max(most.abs())
}

/// A number held against a limit, with by how much.
fn held(o: Out, holds: bool, text: impl Into<String>) -> Out {
    Out { note: Some(text.into()), verdict: Some(if holds { Verdict::Pass } else { Verdict::Fail }), ..o }
}

/// A number that could not be judged, with why.
fn unsure(o: Out, why: impl Into<String>) -> Out {
    Out { note: Some(why.into()), verdict: Some(Verdict::NotChecked), ..o }
}

const E24: [f64; 24] = [1., 1.1, 1.2, 1.3, 1.5, 1.6, 1.8, 2., 2.2, 2.4, 2.7, 3., 3.3, 3.6, 3.9, 4.3, 4.7, 5.1, 5.6, 6.2, 6.8, 7.5, 8.2, 9.1];
const E12: [f64; 12] = [1., 1.2, 1.5, 1.8, 2.2, 2.7, 3.3, 3.9, 4.7, 5.6, 6.8, 8.2];

/// The values of a series in one decade: E96 is worked out, the older ones are a list.
fn series(n: usize) -> Vec<f64> {
    match n {
        12 => E12.to_vec(),
        24 => E24.to_vec(),
        _ => (0..n).map(|i| (10f64.powf(i as f64 / n as f64) * 100.).round() / 100.).collect(),
    }
}

/// Without the dust that sums leave behind: 510 and not 509.99999999999994.
fn tidy(v: f64) -> f64 {
    format!("{v:.6e}").parse().unwrap_or(v)
}

/// The value of a series that is nearest, seen as a ratio.
pub fn nearest(v: f64, n: usize) -> f64 {
    if !(v > 0. && v.is_finite()) {
        return v;
    }
    let ten = 10f64.powf(v.log10().floor());
    series(n).into_iter().map(|x| x * ten).chain([ten * 10.]).min_by(|a, b| (a / v).ln().abs().total_cmp(&(b / v).ln().abs())).map_or(v, tidy)
}

/// The next one that is not smaller.
pub fn above(v: f64, n: usize) -> f64 {
    if !(v > 0. && v.is_finite()) {
        return v;
    }
    let ten = 10f64.powf(v.log10().floor());
    series(n).into_iter().map(|x| x * ten).chain([ten * 10.]).find(|x| *x >= v * (1. - 1e-9)).map_or(v, tidy)
}

/// The largest one that is not larger.
pub fn below(v: f64, n: usize) -> f64 {
    if !(v > 0. && v.is_finite()) {
        return v;
    }
    let ten = 10f64.powf(v.log10().floor());
    series(n).into_iter().map(|x| x * ten).chain([ten * 10.]).rfind(|x| *x <= v * (1. + 1e-9)).map_or(v, tidy)
}

/// The smallest usual resistor that stands a power with half to spare.
fn size(p: f64) -> String {
    match [(0.063, "0402"), (0.1, "0603"), (0.125, "0805"), (0.25, "1206"), (0.5, "1210"), (1., "2512")].iter().find(|s| p <= s.0 / 2.) {
        Some((w, n)) => format!("{n} stands it: {w} W"),
        None => "Too hot for a usual chip resistor: use one that is made for power".into(),
    }
}

fn divider(v: &[f64]) -> Result<Vec<Out>, String> {
    let [vin, want, i] = [v[0], v[1], v[2]];
    if want >= vin {
        return Err("A divider only makes a voltage smaller".into());
    }
    let total = vin / i;
    // Every pair of a series near the wanted current. The best comes close to the voltage, and keeps to the current: a
    // tenth of a percent is lost in parts of 1 %, and a third of the current is not.
    let best = |n: usize| {
        let low = total * want / vin;
        let ten = 10f64.powf(low.log10().floor());
        let all = [ten / 10., ten, ten * 10.].iter().flat_map(|t| series(n).into_iter().map(move |s| s * t)).filter(|r| *r > low / 2.2 && *r < low * 2.2).collect::<Vec<_>>();
        all.into_iter().map(|r2| { let r1 = nearest(r2 * (vin - want) / want, n); (r1, r2, vin * r2 / (r1 + r2)) })
            .min_by(|a, b| { let e = |x: &(f64, f64, f64)| ((x.2 - want) / want).abs() + ((x.0 + x.1) / total).ln().abs() * 5e-3; e(a).total_cmp(&e(b)) })
    };
    let (r1, r2, got) = best(96).ok_or("No pair of resistors fits")?;
    let far = |a: f64, b: f64| vin * r2 * b / (r1 * a + r2 * b);
    Ok(vec![
        main("Upper resistor", r1, "Ω"),
        main("Lower resistor", r2, "Ω"),
        note(out("What it gives", got, "V"), format!("{:+.2} % from what you want, with 1 % values (E96)", (got / want - 1.) * 100.)),
        out("At the least, with 1 % parts", far(1.01, 0.99), "V"),
        out("At the most, with 1 % parts", far(0.99, 1.01), "V"),
        out("Current through it", vin / (r1 + r2), "A"),
        note(out("Resistance of its output", r1 * r2 / (r1 + r2), "Ω"), "What is connected to it should be at least a hundred times this"),
    ])
}

fn led(v: &[f64]) -> Result<Vec<Out>, String> {
    let [supply, drop, i] = [v[0], v[1], v[2]];
    if drop >= supply {
        return Err("The supply is not higher than the LED needs, so it stays dark".into());
    }
    let r = (supply - drop) / i;
    let real = above(r, 24);
    let now = (supply - drop) / real;
    let p = now * now * real;
    Ok(vec![note(main("Resistor", real, "Ω"), format!("Worked out {}, and the next one that is made (E24)", short(r, "Ω"))), out("Current with it", now, "A"), note(out("Heat in the resistor", p, "W"), size(p)), out("Taken from the supply", now * supply, "W")])
}

fn rc(v: &[f64]) -> Result<Vec<Out>, String> {
    let [hz, cap] = [v[0], v[1]];
    let r = 1. / (2. * PI * hz * cap);
    let real = nearest(r, 24);
    let tau = real * cap;
    Ok(vec![note(main("Resistor", real, "Ω"), format!("Worked out {}", short(r, "Ω"))), out("Corner with it", 1. / (2. * PI * tau), "Hz"), out("Time constant", tau, "s"), note(out("Settled to 1 %", tau * 100f64.ln(), "s"), "4.6 time constants"), note(out("At ten times the corner", 1. / 101f64.sqrt(), ""), "A tenth of it is left: 20 dB less")])
}

fn lc(v: &[f64]) -> Result<Vec<Out>, String> {
    let f = 1. / (2. * PI * (v[0] * v[1]).sqrt());
    Ok(vec![main("It rings at", f, "Hz"), note(out("Characteristic impedance", (v[0] / v[1]).sqrt(), "Ω"), "A resistor of this size in series calms it")])
}

fn buck(v: &[f64]) -> Result<Vec<Out>, String> {
    let [vin, vout, i, hz, part, ripple] = [v[0], v[1], v[2], v[3], v[4] / 100., v[5]];
    if vout >= vin {
        return Err("A buck converter only makes a voltage smaller".into());
    }
    let d = vout / vin;
    let swing = i * part;
    let l = above((vin - vout) * d / (hz * swing), 12);
    let swing = (vin - vout) * d / (hz * l);
    let peak = i + swing / 2.;
    let c = swing / (8. * hz * ripple);
    Ok(vec![
        note(main("Coil", l, "H"), "The next one that is made (E12)"),
        note(main("Output capacitor, at least", c, "F"), "As it is at this voltage: a ceramic one can lose more than half of what is printed on it"),
        out("Switch is on", d * 100., "%"),
        out("Current swings by", swing, "A"),
        note(out("Highest coil current", peak, "A"), format!("Take a coil that saturates above {}", short(peak * 1.3, "A"))),
        out("Current in the input capacitor", i * (d * (1. - d)).sqrt(), "A"),
        note(out("Highest swing of the output", swing / (8. * hz * above(c, 12)), "V"), "Without the resistance of the capacitor"),
    ])
}

fn boost(v: &[f64]) -> Result<Vec<Out>, String> {
    let [vin, vout, i, hz, part, good] = [v[0], v[1], v[2], v[3], v[4] / 100., v[5] / 100.];
    if vout <= vin {
        return Err("A boost converter only makes a voltage larger".into());
    }
    let d = 1. - vin * good / vout;
    let into = vout * i / (vin * good);
    let l = above(vin * d / (hz * into * part), 12);
    let swing = vin * d / (hz * l);
    Ok(vec![note(main("Coil", l, "H"), "The next one that is made (E12)"), out("Switch is on", d * 100., "%"), out("Current from the supply", into, "A"), note(out("Highest coil current", into + swing / 2., "A"), "The switch has to stand this, and it is far more than the output current")])
}

fn linear(v: &[f64]) -> Result<Vec<Out>, String> {
    let [vin, vout, i, theta, air, most] = [v[0], v[1], v[2], v[3], v[4], v[5]];
    if vout >= vin {
        return Err("A linear regulator only makes a voltage smaller".into());
    }
    let p = (vin - vout) * i;
    let t = air + p * theta;
    let o = main("Chip gets to", t, "°C");
    Ok(vec![
        if !within(t, most) { held(o, false, format!("{:.0} °C too hot: the limit is {most} °C. Less input voltage, more copper, or a buck converter", t - most)) } else { held(o, true, format!("{:.0} °C below its limit", (most - t).max(0.))) },
        out("Heat", p, "W"),
        out("Of the power that comes out", vout / vin * 100., "%"),
        out("Most current at this air", (most - air) / (theta * (vin - vout)), "A"),
    ])
}

const COPPER: f64 = 1.724e-8;
const OUNCE: f64 = 34.8e-6;

/// IPC-2221: amperes = k * rise^0.44 * (square mils)^0.725.
fn trace_area(i: f64, rise: f64, outside: bool) -> f64 {
    (i / (if outside { 0.048 } else { 0.024 } * rise.powf(0.44))).powf(1. / 0.725)
}

fn trace(v: &[f64]) -> Result<Vec<Out>, String> {
    let [i, rise, oz, long, air] = [v[0], v[1], v[2], v[3], v[4]];
    let thick = oz * OUNCE;
    let wide = |outside| trace_area(i, rise, outside) * 25.4e-6 * 25.4e-6 / thick;
    let (w, inside) = (wide(true), wide(false));
    let r = COPPER * (1. + 0.00393 * (air + rise - 20.)) * long / (w * thick);
    let o = note(main("Width on the outside", w, "m"), "By IPC-2221, for a trace alone in still air");
    Ok(vec![
        if i > 35. || rise > 100. || w > 10.2e-3 { note(o, "Outside of what IPC-2221 was measured for: up to 35 A, 100 °C and 10 mm") } else { o },
        main("Width on an inner layer", inside, "m"),
        out("Resistance, when warm", r, "Ω"),
        out("Voltage lost", r * i, "V"),
        out("Heat", r * i * i, "W"),
    ])
}

fn via(v: &[f64]) -> Result<Vec<Out>, String> {
    let [hole, plate, long, rise, i] = [v[0], v[1], v[2], v[3], v[4]];
    let area = PI * (hole + plate) * plate;
    let mils = area / (25.4e-6 * 25.4e-6);
    let most = 0.048 * rise.powf(0.44) * mils.powf(0.725);
    let r = COPPER * long / area;
    Ok(vec![main("One via carries", most, "A"), main("Vias for your current", (i / most).ceil(), ""), out("Resistance of one", r, "Ω"), out("Inductance of one", 0.2e-6 * long * ((4. * long / hole).ln() + 1.), "H")])
}

/// Hammerstad and Jensen, with the thickness of the copper: within 1 % of a field solver for usual boards.
pub fn strip(w: f64, h: f64, t: f64, er: f64) -> (f64, f64) {
    let u = w / h;
    let t = t / h;
    let coth = |x: f64| 1. / x.tanh();
    let du1 = if t > 0. { t / PI * (1. + 4. * std::f64::consts::E / (t * coth((6.517 * u).sqrt()).powi(2))).ln() } else { 0. };
    let dur = du1 * (1. + 1. / (er - 1.).max(0.).sqrt().cosh()) / 2.;
    let (u1, ur) = (u + du1, u + dur);
    let z01 = |u: f64| 376.73 / (2. * PI) * ((6. + (2. * PI - 6.) * (-(30.666 / u).powf(0.7528)).exp()) / u + (1. + 4. / (u * u)).sqrt()).ln();
    let a = 1. + ((ur.powi(4) + (ur / 52.).powi(2)) / (ur.powi(4) + 0.432)).ln() / 49. + (1. + (ur / 18.1).powi(3)).ln() / 18.7;
    let b = 0.564 * ((er - 0.9) / (er + 3.)).powf(0.053);
    let e = (er + 1.) / 2. + (er - 1.) / 2. * (1. + 10. / ur).powf(-a * b);
    (z01(ur) / e.sqrt(), e * (z01(u1) / z01(ur)).powi(2))
}

fn microstrip(v: &[f64]) -> Result<Vec<Out>, String> {
    let [want, h, oz, er] = [v[0], v[1], v[2], v[3]];
    if er < 1. {
        return Err("The dielectric constant is never below 1".into());
    }
    let t = oz * OUNCE;
    let (mut a, mut b) = (h * 0.02, h * 60.);
    if !(strip(b, h, t, er).0..strip(a, h, t, er).0).contains(&want) {
        return Err("No width on this board gives that impedance".into());
    }
    for _ in 0..80 {
        let m = (a * b).sqrt();
        if strip(m, h, t, er).0 > want { a = m } else { b = m }
    }
    let w = (a * b).sqrt();
    let (z, e) = strip(w, h, t, er);
    let (low, high) = (strip(w * 1.1, h * 0.9, t, er).0, strip(w * 0.9, h * 1.1, t, er).0);
    Ok(vec![note(main("Width", w, "m"), "On the outside, over a whole plane. Solder mask takes off 1 to 3 Ω"), out("Impedance", z, "Ω"), out("With 10 % off in the making, from", low, "Ω"), out("to", high, "Ω"), out("Time for a metre", e.sqrt() / 299_792_458., "s")])
}

fn pullup(v: &[f64]) -> Result<Vec<Out>, String> {
    let [vdd, cap, hz] = [v[0], v[1], v[2]];
    let (rise, sink) = if hz <= 100e3 { (1000e-9, 3e-3) } else if hz <= 400e3 { (300e-9, 3e-3) } else if hz <= 1e6 { (120e-9, 20e-3) } else { return Err("This is for I2C up to 1 MHz".into()) };
    let low = if vdd > 2. { 0.4 } else { 0.2 * vdd };
    // At 2 V and below, the lower level of 0.2 Vdd is promised at 2 mA, also at 1 MHz: the 20 mA there are at 0.4 V, which is
    // above that level (NXP UM10204, the rows VOL2 and IOL).
    let sink = if vdd <= 2. { 2e-3 } else { sink };
    let (least, most) = ((vdd - low) / sink, rise / (0.8473 * cap));
    if least > most {
        return Err(format!("No resistor fits: the wires have too much capacitance for {}. Use a slower clock or a bus buffer", short(hz, "Hz")));
    }
    Ok(vec![note(main("Take", nearest((least * most).sqrt(), 24), "Ω"), "One on SDA and one on SCL, for the whole bus"), note(out("At least", least, "Ω"), format!("A chip has to pull the bus down to {} at {}. One that promises more current at that level may have a smaller one", short(low, "V"), short(sink, "A"))), note(out("At most", most, "Ω"), "Above this the edges are too slow")])
}

fn adc(v: &[f64]) -> Result<Vec<Out>, String> {
    let [bits, vref, at] = [v[0].round(), v[1], v[2]];
    if !(1. ..=32.).contains(&bits) {
        return Err("Bits go from 1 to 32".into());
    }
    let n = 2f64.powf(bits);
    let lsb = vref / n;
    // Exactly on a step it reads that step: 43 mV in steps of 1 mV is 42.99999999999999 in a computer.
    let steps = at / lsb;
    let whole = steps.round();
    let count = if (steps - whole).abs() <= 1e-12 * whole.abs().max(1.) { whole } else { steps.floor() }.clamp(0., n - 1.);
    Ok(vec![main("One step", lsb, "V"), main("What it reads", count, ""), out("Highest number", n - 1., ""), note(out("Best signal over noise", 6.02 * bits + 1.76, "dB"), "Of a perfect converter. A real one gives one or two bits less")])
}

fn gain(v: &[f64]) -> Result<Vec<Out>, String> {
    let [want, rg, gbw] = [v[0], v[1], v[2]];
    if want < 1. {
        return Err("This circuit cannot make a signal smaller".into());
    }
    let rf = nearest(rg * (want - 1.).max(1e-9), 96);
    let got = 1. + rf / rg;
    Ok(vec![note(main("Feedback resistor", rf, "Ω"), "From the output to the minus input (E96)"), out("Gain with it", got, ""), out("In decibels", 20. * got.log10(), "dB"), note(out("Works up to", gbw / got, "Hz"), "There 30 % of the signal is gone. Stay ten times below")])
}

fn timer(v: &[f64]) -> Result<Vec<Out>, String> {
    let [ra, rb, cap] = [v[0], v[1], v[2]];
    let (high, low) = (2f64.ln() * (ra + rb) * cap, 2f64.ln() * rb * cap);
    Ok(vec![main("Frequency", 1. / (high + low), "Hz"), out("High for", high, "s"), out("Low for", low, "s"), out("High part", high / (high + low) * 100., "%")])
}

fn battery(v: &[f64]) -> Result<Vec<Out>, String> {
    let [cap, awake, asleep, on, every, use_] = [v[0], v[1], v[2], v[3], v[4], v[5] / 100.];
    if on > every {
        return Err("It cannot be awake longer than the whole time".into());
    }
    let mean = (awake * on + asleep * (every - on)) / every;
    let h = cap * use_ / mean;
    Ok(vec![main("It lasts", h / 24., "days"), out("That is", h, "h"), out("Mean current", mean, "A"), note(out("Of it while asleep", asleep * (every - on) / every / mean * 100., "%"), "Work on the larger part first")])
}

fn wire(v: &[f64]) -> Result<Vec<Out>, String> {
    let [awg, long, i, volts] = [v[0], v[1], v[2], v[3]];
    let d = 0.127e-3 * 92f64.powf((36. - awg) / 39.);
    let a = PI * d * d / 4.;
    let r = COPPER * 2. * long / a;
    let lost = r * i;
    let o = main("Voltage lost, there and back", lost, "V");
    Ok(vec![
        note(o, format!("{:.1} % of the supply{}", lost / volts * 100., if lost / volts > 0.03 { ". More than 3 % is much" } else { "" })),
        out("Cross section", a * 1e6, "mm²"),
        out("Diameter of the copper", d, "m"),
        out("Resistance", r, "Ω"),
        out("Heat in the wire", lost * i, "W"),
        note(out("Current for each mm²", i / (a * 1e6), "A"), if i / (a * 1e6) > 10. { "Hot in a bundle: take a thicker wire" } else { "Fine for a short wire in free air" }),
    ])
}

fn decibel(v: &[f64]) -> Result<Vec<Out>, String> {
    let w = 10f64.powf((v[0] - 30.) / 10.);
    Ok(vec![main("Power", w, "W"), main("Effective voltage at this impedance", (w * v[1]).sqrt(), "V"), out("From peak to peak", (w * v[1]).sqrt() * 8f64.sqrt(), "V")])
}

fn mosfet(v: &[f64]) -> Result<Vec<Out>, String> {
    let [volts, i, r, q, gate, hz, d, theta] = [v[0], v[1], v[2], v[3], v[4], v[5], v[6] / 100., v[7]];
    let hot = r * 1.5;
    let on = i * i * hot * d;
    let edge = q / gate;
    let switching = volts * i * edge * hz;
    let p = on + switching;
    let o = main("Gets warmer than the air by", p * theta, "°C");
    Ok(vec![
        if p * theta > 80. { note(o, "Too hot for a summer day: more copper, less resistance, or a slower switch") } else { o },
        out("Heat in all", p, "W"),
        note(out("While it is on", on, "W"), "With half more resistance, since it is warm"),
        note(out("While it switches", switching, "W"), "Two edges, each a triangle of voltage and current"),
        out("One edge takes", edge, "s"),
    ])
}

fn crystal(v: &[f64]) -> Result<Vec<Out>, String> {
    if v[0] <= v[1] {
        return Err("The traces alone are more than the crystal wants".into());
    }
    let c = 2. * (v[0] - v[1]);
    Ok(vec![note(main("Each of the two capacitors", nearest(c, 24), "F"), format!("Worked out {}. Use C0G", short(c, "F")))])
}

fn thermistor(v: &[f64]) -> Result<Vec<Out>, String> {
    let [r25, beta, pull, t] = [v[0], v[1], v[2], v[3]];
    let at = |t: f64| r25 * (beta * (1. / (t + 273.15) - 1. / 298.15)).exp();
    let part = |t: f64| at(t) / (at(t) + pull);
    Ok(vec![main("Resistance", at(t), "Ω"), note(main("Part of the supply", part(t) * 100., "%"), "With the thermistor at ground"), out("Change for one degree", (part(t + 0.5) - part(t - 0.5)) * 100., "%"), note(out("It sees best near", { let (mut best, mut at_t) = (0., 0.); for k in -40..=125 { let s = (part(f64::from(k) + 0.5) - part(f64::from(k) - 0.5)).abs(); if s > best { (best, at_t) = (s, f64::from(k)) } } at_t }, "°C"), "Change the other resistor to move this")])
}

fn shunt(v: &[f64]) -> Result<Vec<Out>, String> {
    let [i, full, gain] = [v[0], v[1], v[2]];
    let r = full / gain / i;
    // Never more than worked out, or the converter is full before the current is. And always one that is made.
    let real = { let a = above(r, 24); if a > r * 1.0001 { below(r, 24) } else { a } };
    let p = i * i * real;
    Ok(vec![main("Shunt", real, "Ω"), note(out("Heat at full current", p, "W"), size(p)), out("At the amplifier's output", i * real * gain, "V"), note(out("Lost for the load", i * real, "V"), "Connect the amplifier right at the pads of the shunt")])
}

fn holdup(v: &[f64]) -> Result<Vec<Out>, String> {
    let [i, t, from, to] = [v[0], v[1], v[2], v[3]];
    if to >= from {
        return Err("The voltage has to fall".into());
    }
    let c = i * t / (from - to);
    Ok(vec![main("Capacitor", above(c, 12), "F"), out("At least", c, "F"), out("Energy taken", (from * from - to * to) * c / 2., "J")])
}

fn wave(v: &[f64]) -> Result<Vec<Out>, String> {
    let l = 299_792_458. / v[0];
    let inside = l / v[1].sqrt();
    Ok(vec![main("Wavelength in air", l, "m"), main("Quarter wave antenna", l / 4. * 0.95, "m"), out("Wavelength on the board", inside, "m"), note(out("A trace counts as long from", inside / 10., "m"), "A tenth of the wave: from here its impedance matters")])
}

fn link(v: &[f64]) -> Result<Vec<Out>, String> {
    let [hz, far, send, gains, hear] = [v[0], v[1], v[2], v[3], v[4]];
    let lost = 20. * (4. * PI * far * hz / 299_792_458.).log10();
    let got = send + gains - lost;
    let spare = got - hear;
    let o = main("To spare", spare, "dB");
    Ok(vec![if spare < 10. { note(o, "Too little: want 10 dB in the open, and 20 dB between houses and trees") } else { o }, out("Lost on the way", lost, "dB"), out("What arrives", got, "dBm"), note(out("Farthest, with 10 dB to spare", far * 10f64.powf((spare - 10.) / 20.), "m"), "In the open, with both antennas in sight of each other")])
}

use std::f64::consts::PI;

pub const ALL: &[Calc] = &[
    Calc { id: "divider", title: "Voltage divider", group: "Every day", also: "resistor ratio feedback", fields: &[f("Input", "V", 12.), f("Output you want", "V", 3.3), f("Current through it", "A", 1e-3)], how: "Vout = Vin · R2 / (R1 + R2)", work: divider },
    Calc { id: "led", title: "Resistor for an LED", group: "Every day", also: "light series", fields: &[f("Supply", "V", 5.), f("Voltage of the LED", "V", 2.), f("Current", "A", 10e-3)], how: "R = (V − Vf) / I", work: led },
    Calc { id: "rc", title: "RC filter", group: "Every day", also: "low pass high pass corner time constant", fields: &[f("Corner", "Hz", 1e3), f("Capacitor", "F", 100e-9)], how: "f = 1 / (2π · R · C)", work: rc },
    Calc { id: "adc", title: "Steps of a converter", group: "Every day", also: "adc dac lsb bits resolution", fields: &[f("Bits", "", 12.), f("Reference", "V", 3.3), f("Voltage at its input", "V", 1.)], how: "step = Vref / 2^bits", work: adc },
    Calc { id: "battery", title: "How long a battery lasts", group: "Every day", also: "sleep current life capacity", fields: &[f("Capacity", "Ah", 1.), f("Current awake", "A", 50e-3), f("Current asleep", "A", 20e-6), f("Awake for", "s", 1.), f("Every", "s", 60.), f("Part you can use", "%", 80.)], how: "hours = capacity / mean current", work: battery },
    Calc { id: "pullup", title: "Pull-up for I2C", group: "Every day", also: "bus resistor sda scl", fields: &[f("Supply", "V", 3.3), f("Capacitance of the bus", "F", 100e-12), f("Clock", "Hz", 400e3)], how: "Rmin = (Vdd − Vol) / Iol,  Rmax = tr / (0.8473 · Cb)", work: pullup },
    analog::RESISTOR,
    analog::DIVIDER,
    Calc { id: "gain", title: "Gain of an op amp", group: "Every day", also: "non inverting amplifier", fields: &[f("Gain", "", 10.), f("Resistor to ground", "Ω", 1e3), f("Gain-bandwidth", "Hz", 1e6)], how: "G = 1 + Rf / Rg", work: gain },
    Calc { id: "buck", title: "Buck converter", group: "Power", also: "step down switching inductor coil smps", fields: &[f("Input, the highest", "V", 12.), f("Output", "V", 3.3), f("Output current", "A", 2.), f("Frequency", "Hz", 500e3), f("Swing of the coil current", "%", 30.), f("Swing of the output", "V", 20e-3)], how: "L = (Vin − Vout) · D / (f · ΔI),  C = ΔI / (8 · f · ΔV)", work: buck },
    Calc { id: "boost", title: "Boost converter", group: "Power", also: "step up switching inductor coil", fields: &[f("Input, the lowest", "V", 3.), f("Output", "V", 5.), f("Output current", "A", 1.), f("Frequency", "Hz", 1e6), f("Swing of the coil current", "%", 30.), f("Efficiency", "%", 90.)], how: "D = 1 − η · Vin / Vout,  L = Vin · D / (f · ΔI)", work: boost },
    Calc { id: "linear", title: "Heat of a linear regulator", group: "Power", also: "ldo junction temperature thermal", fields: &[f("Input", "V", 5.), f("Output", "V", 3.3), f("Current", "A", 0.3), f("Thermal resistance to air", "°C/W", 60.), f("Air", "°C", 40.), f("Limit of the chip", "°C", 125.)], how: "Tj = Ta + (Vin − Vout) · I · θ", work: linear },
    Calc { id: "mosfet", title: "Heat of a MOSFET", group: "Power", also: "switching loss conduction transistor", fields: &[f("Voltage", "V", 24.), f("Current", "A", 10.), f("Resistance when on", "Ω", 5e-3), f("Switching charge", "C", 10e-9), f("Gate current", "A", 1.), f("Frequency", "Hz", 20e3), f("On for", "%", 50.), f("Thermal resistance to air", "°C/W", 40.)], how: "P = I² · R · D + V · I · t · f", work: mosfet },
    Calc { id: "shunt", title: "Shunt to measure a current", group: "Power", also: "sense resistor amplifier", fields: &[f("Highest current", "A", 10.), f("Full scale of the converter", "V", 3.), f("Gain of the amplifier", "", 50.)], how: "R = Vfull / (gain · I)", work: shunt },
    Calc { id: "holdup", title: "Capacitor that holds a supply", group: "Power", also: "hold up bulk power loss supercap", fields: &[f("Current", "A", 0.1), f("Time", "s", 10e-3), f("From", "V", 5.), f("Down to", "V", 4.)], how: "C = I · t / ΔV", work: holdup },
    power::INDUCTOR,
    power::RAIL,
    power::MAINS,
    Calc { id: "trace", title: "Width of a trace", group: "Board", also: "pcb copper current ipc 2221 temperature", fields: &[f("Current", "A", 2.), f("May get warmer by", "°C", 10.), f("Copper", "oz", 1.), f("Length", "m", 50e-3), f("Air", "°C", 25.)], how: "IPC-2221: I = k · ΔT^0.44 · A^0.725", work: trace },
    Calc { id: "via", title: "Current of a via", group: "Board", also: "pcb hole plating thermal", fields: &[f("Hole", "m", 0.3e-3), f("Plating", "m", 25e-6), f("Through the board", "m", 1.6e-3), f("May get warmer by", "°C", 10.), f("Your current", "A", 3.)], how: "IPC-2221 over the ring of copper in the hole", work: via },
    Calc { id: "microstrip", title: "Trace of 50 Ω", group: "Board", also: "microstrip impedance rf usb antenna controlled", fields: &[f("Impedance", "Ω", 50.), f("Height over the plane", "m", 0.2e-3), f("Copper", "oz", 1.), f("Dielectric constant", "", 4.3)], how: "Hammerstad and Jensen, with the thickness of the copper", work: microstrip },
    board::STRIPLINE,
    board::PAIR,
    board::PAIR_INSIDE,
    board::TERMINATION,
    board::SPACING,
    Calc { id: "wire", title: "Voltage lost in a wire", group: "Board", also: "awg gauge cable drop harness", fields: &[f("Gauge", "AWG", 18.), f("Length, one way", "m", 1.), f("Current", "A", 5.), f("Supply", "V", 12.)], how: "d = 0.127 mm · 92^((36 − AWG) / 39),  R = ρ · 2 · l / A", work: wire },
    Calc { id: "lc", title: "Where a coil and a capacitor ring", group: "Signals", also: "resonance lc tank", fields: &[f("Coil", "H", 10e-6), f("Capacitor", "F", 100e-9)], how: "f = 1 / (2π · √(L · C))", work: lc },
    Calc { id: "timer", title: "555 timer", group: "Signals", also: "astable oscillator ne555", fields: &[f("Ra", "Ω", 1e3), f("Rb", "Ω", 10e3), f("Capacitor", "F", 100e-9)], how: "f = 1 / (ln 2 · (Ra + 2 · Rb) · C)", work: timer },
    Calc { id: "crystal", title: "Capacitors of a crystal", group: "Signals", also: "load capacitance oscillator clock", fields: &[f("Load the crystal wants", "F", 12.5e-12), f("Of traces and pins", "F", 4e-12)], how: "C = 2 · (CL − Cs)", work: crystal },
    Calc { id: "thermistor", title: "Thermistor", group: "Signals", also: "ntc temperature beta sensor", fields: &[f("At 25 °C", "Ω", 10e3), f("Beta", "K", 3950.), f("The other resistor", "Ω", 10e3), f("Temperature", "°C", 60.)], how: "R = R25 · exp(β · (1/T − 1/298.15))", work: thermistor },
    filter::FILTER,
    analog::GAIN_STAGE,
    analog::STAGE,
    analog::FEEDBACK_CAPACITOR,
    analog::ERRORS,
    analog::RESISTOR_NOISE,
    analog::NOISE,
    analog::ADC_SYSTEM,
    analog::ADC_DRIVE,
    Calc { id: "decibel", title: "dBm in watts and volts", group: "Radio", also: "power decibel rf", fields: &[f("Level", "dBm", 10.), f("Impedance", "Ω", 50.)], how: "P = 1 mW · 10^(dBm / 10)", work: decibel },
    Calc { id: "wave", title: "Wavelength and antenna", group: "Radio", also: "quarter wave frequency rf", fields: &[f("Frequency", "Hz", 2.45e9), f("Dielectric constant on the board", "", 3.2)], how: "λ = c / f", work: wave },
    Calc { id: "link", title: "How far a radio reaches", group: "Radio", also: "link budget range telemetry lora friis", fields: &[f("Frequency", "Hz", 915e6), f("Distance", "m", 5e3), f("Sender", "dBm", 20.), f("Gain of both antennas", "dB", 4.), f("The receiver hears down to", "dBm", -110.)], how: "Friis: loss = 20 · log(4π · d / λ)", work: link },
    Calc { id: "lmatch", title: "Match with a coil and a capacitor", group: "Radio", also: "l match network impedance matching antenna lc", fields: &[f("Frequency", "Hz", 915e6), f("Resistance of the source", "Ω", 50.), f("Reactance of the source", "Ω", 0.), f("Resistance of the load", "Ω", 20.), f("Reactance of the load", "Ω", -30.)], how: "Parallel part at the higher resistance, series part at the other: Re Z = Rs, Im Z = −Xs", work: rf::lmatch },
    Calc { id: "cpwg", title: "Coplanar line over ground", group: "Radio", also: "coplanar waveguide with ground gcpw cpwg cbcpw impedance phase length", fields: &[f("Width of the trace", "m", 0.35e-3), f("Gap to the ground beside it", "m", 0.2e-3), f("Height over the plane", "m", 0.2e-3), f("Dielectric constant", "", 4.3), f("Frequency", "Hz", 2.45e9), f("Phase you want", "°", 90.)], how: "Z = 60π / √εeff / (K(k)/K(k′) + K(k1)/K(k1′)),  k = w / (w + 2s)", work: rf::cpwg },
    Calc { id: "budget", title: "Link budget with noise figure", group: "Radio", also: "sensitivity receiver snr noise floor bandwidth margin friis", fields: &[f("Frequency", "Hz", 2.44e9), f("Distance", "m", 100.), f("Sender", "dBm", 10.), f("Gain of both antennas", "dB", 0.), f("Other losses", "dB", 3.), f("Noise figure", "dB", 6.), f("Bandwidth", "Hz", 1e6), f("Signal over noise it needs", "dB", 10.)], how: "sensitivity = 10 · log(k · 290 K · B / 1 mW) + NF + SNR", work: rf::budget },
];

/// Fields that may be zero or less.
fn free(f: &Field) -> bool {
    if f.name.starts_with("Reactance") {
        return true;
    }
    matches!(f.unit, "°C" | "dBm" | "dB") || f.name == "Current asleep" || f.name == "Gauge"
}

impl Calc {
    pub fn find(id: &str) -> Option<&'static Calc> {
        ALL.iter().find(|c| c.id == id)
    }

    /// What a person must not take this answer for. It stands above the inputs in the window, on the terminal and in the JSON.
    pub fn not_covered(&self) -> Option<&'static str> {
        Some(match self.id {
            "mains-supply" => "DANGER: mains voltage kills. This works out the low-voltage side only. Not checked here: isolation, creepage and clearance, the fuse, earth, the inrush current when it is switched on, the ripple current of the capacitor, the heat of the diodes and the transformer, and every safety standard. A qualified person has to judge the mains side.",
            "gain-stage" => "Not checked here: whether the inputs may be at these voltages (the common-mode range of the op amp), a load or a capacitance at the output, bias current and drift (see error-budget), and the open-loop gain. Gain-bandwidth, slew rate and offset are taken as you give them: give the worst of the data sheet, not the typical.",
            "feedback-capacitor" => "Not checked here: a capacitance at the output, and the spread of the gain-bandwidth. The op amp is taken as two poles, the second one from its phase margin at a gain of 1. A real one can have more. Look at a step on the bench.",
            _ => return None,
        })
    }

    pub fn run(&self, v: &[f64]) -> Result<Vec<Out>, String> {
        if v.len() != self.fields.len() {
            return Err(format!("It needs {} numbers", self.fields.len()));
        }
        for (v, f) in v.iter().zip(self.fields) {
            if !f.pick.is_empty() {
                if v.fract() != 0. || !(1. ..=f.pick.len() as f64).contains(v) {
                    return Err(format!("{} is one of: {}", f.name, f.pick.join(", ")));
                }
            } else if f.zero && *v < 0. {
                return Err(format!("{} is never below nothing", f.name));
            } else if !v.is_finite() || (*v <= 0. && !f.zero && !free(f)) || (f.name == "Current asleep" && *v < 0.) {
                return Err(format!("{} has to be more than nothing", f.name));
            }
        }
        let out = (self.work)(v)?;
        if out.iter().any(|o| !o.value.is_finite()) {
            return Err("These numbers do not go together".into());
        }
        Ok(out)
    }
}

/// Units that take no prefix: nobody writes a millipercent.
pub fn plain(unit: &str) -> bool {
    matches!(unit, "" | "%" | "°C" | "dB" | "dBm" | "h" | "days" | "mm²" | "oz" | "°" | "AWG" | "°C/W" | "K" | "V/µs" | "ppm/°C" | "LSB" | "bits")
}

/// What stands in the box of a field: "4.7 kΩ", or the words of a choice.
pub fn shown(f: &Field, v: f64) -> String {
    f.pick.get((v as usize).wrapping_sub(1)).map_or_else(|| short(v, f.unit), |w| (*w).to_string())
}

/// The ways a unit is written, its own first. Nothing else after a number is taken for it: 5 A are not 5 V.
fn spellings(unit: &str) -> Vec<&str> {
    let more: &[&str] = match unit {
        "Ω" => &["\u{2126}", "ohm", "ohms", "Ohm", "Ohms"],
        "°C" => &["C", "degC"],
        "V/µs" => &["V/us"],
        "V/°C" => &["V/C", "V/K"],
        "°C/W" => &["C/W", "K/W"],
        "ppm/°C" => &["ppm/C", "ppm/K"],
        "V/√Hz" => &["V/rtHz", "V/sqrt(Hz)"],
        "A/√Hz" => &["A/rtHz", "A/sqrt(Hz)"],
        _ => &[],
    };
    [unit].iter().chain(more).copied().collect()
}

/// A prefix at the beginning of a text, and what follows it.
fn prefix(s: &str) -> Option<(f64, &str)> {
    if s.get(..3).is_some_and(|m| m.eq_ignore_ascii_case("meg")) {
        return Some((1e6, &s[3..]));
    }
    let c = s.chars().next()?;
    let k = match c {
        'f' => 1e-15,
        'p' => 1e-12,
        'n' => 1e-9,
        'u' | 'µ' | 'μ' => 1e-6,
        'm' => 1e-3,
        'k' | 'K' => 1e3,
        'M' => 1e6,
        'G' => 1e9,
        _ => return None,
    };
    Some((k, &s[c.len_utf8()..]))
}

/// The number that a text says for a field: "4k7", "100n", "5 nV/√Hz", or the words of a choice, of which the start or the
/// end is enough when only one has it. A comma is not read here, since it can mean two numbers. None when it is no number,
/// or a number in another unit.
pub fn read(f: &Field, text: &str) -> Option<f64> {
    let text = text.trim();
    if !f.pick.is_empty() {
        let want = cli::key(text);
        let is = |full: bool| f.pick.iter().enumerate().filter(|(_, w)| if full { cli::key(w) == want } else { !want.is_empty() && (cli::key(w).starts_with(&want) || cli::key(w).ends_with(&format!("-{want}"))) }).map(|(i, _)| i as f64 + 1.).collect::<Vec<_>>();
        return is(true).first().copied().or_else(|| match is(false)[..] { [one] => Some(one), _ => None });
    }
    // The number itself: a sign, digits and a point, and an exponent only with its digits.
    let digits = |s: &str| s.bytes().take_while(u8::is_ascii_digit).count();
    let sign = usize::from(text.starts_with(['-', '+']));
    let mut end = sign + text[sign..].bytes().take_while(|b| b.is_ascii_digit() || *b == b'.').count();
    let mantissa = end;
    if text[end..].starts_with(['e', 'E']) {
        let at = end + 1 + usize::from(text[end + 1..].starts_with(['-', '+']));
        if digits(&text[at..]) > 0 {
            end = at + digits(&text[at..]);
        }
    }
    let (head, tail) = (&text[..end], text[end..].trim_start());
    let names = spellings(f.unit);
    let unit = |s: &str| s.is_empty() || names.contains(&s);
    let number = |s: &str, k: f64| s.parse::<f64>().ok().map(|v| v * k).filter(|v| v.is_finite());
    if unit(tail) {
        return number(head, 1.);
    }
    if plain(f.unit) {
        return None;
    }
    // "4R7" and "10R" are ways to write ohms only.
    let (k, rest) = match tail.strip_prefix(['R', 'r']) {
        Some(rest) if f.unit == "Ω" => (1., rest),
        _ => prefix(tail)?,
    };
    // "4k7": what stands after the prefix is behind the point.
    let n = digits(rest);
    if n > 0 {
        return if end == mantissa && !head.contains('.') && unit(rest[n..].trim_start()) { number(&format!("{}{}.{}", head, if end == sign { "0" } else { "" }, &rest[..n]), k) } else { None };
    }
    if unit(rest.trim_start()) { number(head, k) } else { None }
}

/// "4.7 kΩ". Units that take no prefix stay as they are.
pub fn short(v: f64, unit: &str) -> String {
    let plain = plain(unit);
    let (mut v, mut p) = (v, "");
    if !plain && v != 0. && v.is_finite() {
        for (k, name) in [(1e9, "G"), (1e6, "M"), (1e3, "k"), (1., ""), (1e-3, "m"), (1e-6, "µ"), (1e-9, "n"), (1e-12, "p"), (1e-15, "f")] {
            if v.abs() >= k * 0.99995 || k == 1e-15 {
                (v, p) = (v / k, name);
                break;
            }
        }
    }
    // Four digits that count, without zeros at the end.
    let places = if v == 0. { 0 } else { (3 - v.abs().log10().floor() as i32).clamp(0, 9) as usize };
    let s = format!("{v:.places$}");
    let s = if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.') } else { &s };
    format!("{s}{}{p}{unit}", if unit.is_empty() && p.is_empty() { "" } else { " " })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn go(id: &str, v: &[f64]) -> Vec<Out> {
        Calc::find(id).unwrap().run(v).unwrap()
    }

    fn near(a: f64, b: f64, part: f64) {
        assert!((a / b - 1.).abs() <= part, "{a} is not {b}");
    }

    #[test]
    fn every_one_works_with_what_stands_there_at_first() {
        for c in ALL {
            let o = c.run(&c.fields.iter().map(|f| f.at).collect::<Vec<_>>()).unwrap_or_else(|e| panic!("{}: {e}", c.id));
            assert!(o.iter().any(|o| o.main), "{}", c.id);
            assert!(c.run(&vec![0.; c.fields.len()]).is_err(), "{} takes nothing for a number", c.id);
            assert!(c.run(&vec![f64::NAN; c.fields.len()]).is_err());
        }
        assert_eq!(ALL.iter().map(|c| c.id).collect::<std::collections::BTreeSet<_>>().len(), ALL.len());
    }

    #[test]
    fn they_agree_with_the_books() {
        let o = go("divider", &[12., 3.3, 1e-3]);
        near(o[2].value, 3.3, 0.007);
        near(o[5].value, 1e-3, 0.12);
        assert_eq!(go("led", &[5., 2., 10e-3])[0].value, 300.);
        assert_eq!(go("led", &[12., 2., 20e-3])[0].value, 510.);
        assert_eq!(go("rc", &[1e3, 100e-9])[0].value, 1600.);
        near(go("lc", &[10e-6, 100e-9])[0].value, 159_155., 1e-4);
        near(go("adc", &[12., 3.3, 1.])[0].value, 805.66e-6, 1e-4);
        assert_eq!(go("adc", &[10., 5., 2.5])[1].value, 512.);
        // 4.096 V in 12 bits is 1 mV a step: 43 mV reads 43, and a hair under it 42.
        assert_eq!(go("adc", &[12., 4.096, 0.043])[1].value, 43.);
        assert_eq!(go("adc", &[12., 4.096, 0.042_999_9])[1].value, 42.);
        assert_eq!(go("adc", &[12., 4.096, 4.096])[1].value, 4095.);
        // NXP UM10204: 3.3 V, fast mode, 100 pF gives 966.7 ohm to 3.54 kilohm.
        let o = go("pullup", &[3.3, 100e-12, 400e3]);
        near(o[1].value, 966.7, 1e-3);
        near(o[2].value, 3540., 1e-3);
        // At 1.8 V: 0.36 V at 2 mA.
        near(go("pullup", &[1.8, 100e-12, 400e3])[1].value, 720., 1e-3);
        // At 1 MHz the same: (1.8 V - 0.36 V) / 2 mA, and 120 ns / (0.8473 x 100 pF). It said 72 ohm and 330 ohm.
        let o = go("pullup", &[1.8, 100e-12, 1e6]);
        near(o[1].value, 720., 1e-3);
        near(o[2].value, 1416.3, 1e-3);
        near(o[0].value, 1000., 1e-3);
        // Above 2 V it stays 20 mA at 0.4 V.
        near(go("pullup", &[3.3, 100e-12, 1e6])[1].value, 145., 1e-3);
        // 1 A, 10 degrees, 1 oz outside: 11.8 mil. Two amperes: 30.8 mil.
        near(go("trace", &[1., 10., 1., 0.05, 25.])[0].value, 11.8 * 25.4e-6, 0.01);
        near(go("trace", &[2., 10., 1., 0.05, 25.])[0].value, 30.8 * 25.4e-6, 0.01);
        // The tables of wire: AWG 18 is 1.024 mm and 0.823 square millimetres, 20.95 ohm for a kilometre.
        let o = go("wire", &[18., 0.5, 1., 12.]);
        near(o[2].value, 1.024e-3, 1e-3);
        near(o[1].value, 0.823, 2e-3);
        near(o[3].value, 20.95e-3, 2e-3);
        near(go("timer", &[1e3, 10e3, 100e-9])[0].value, 687., 2e-3);
        near(go("thermistor", &[10e3, 3950., 10e3, 25.])[0].value, 10e3, 1e-9);
        near(go("thermistor", &[10e3, 3950., 10e3, 60.])[0].value, 2487., 2e-3);
        near(go("decibel", &[30., 50.])[0].value, 1., 1e-9);
        near(go("decibel", &[0., 50.])[1].value, 0.2236, 1e-3);
        near(go("crystal", &[12.5e-12, 4e-12])[0].value, 17e-12, 0.07);
        near(go("linear", &[5., 3.3, 0.3, 60., 40., 125.])[0].value, 70.6, 1e-3);
        // Free space at 2.4 GHz over a kilometre loses 100.05 dB.
        near(go("link", &[2.4e9, 1e3, 20., 0., -100.])[1].value, 100.05, 1e-4);
        near(go("holdup", &[0.1, 10e-3, 5., 4.])[1].value, 1e-3, 1e-9);
        near(go("buck", &[12., 3.3, 2., 500e3, 30., 20e-3])[2].value, 27.5, 1e-9);
        near(go("buck", &[12., 3.3, 2., 500e3, 30., 20e-3])[0].value, 8.2e-6, 1e-9);
    }

    #[test]
    fn a_trace_has_the_impedance_of_the_tables() {
        // Without thickness: w/h of 1.87 at 4.4 and 50 ohm, and air at w/h of 1 gives 126.5.
        near(strip(1., 1., 0., 1.0001).0, 126.5, 2e-3);
        near(strip(1.91, 1., 0., 4.4).0, 50., 6e-3);
        near(strip(1., 1., 0., 9.8).0, 49.4, 0.01);
        let w = go("microstrip", &[50., 0.2e-3, 1., 4.3]);
        near(w[1].value, 50., 1e-6);
        assert!((0.33e-3..0.40e-3).contains(&w[0].value), "{}", w[0].value);
        assert!(w[2].value < 50. && w[3].value > 50.);
    }

    #[test]
    fn parts_that_are_made() {
        assert_eq!((nearest(4400., 24), nearest(4500., 12), above(4710., 24), nearest(9.9e-6, 12), above(9.3, 12)), (4300., 4700., 5100., 10e-6, 10.));
        near(nearest(1234., 96), 1240., 1e-9);
        assert_eq!((series(96).len(), series(96)[95]), (96, 9.76));
        assert_eq!((short(4700., "Ω"), short(1e-7, "F"), short(0., "V"), short(27.5, "%"), short(0.00001234, "A"), short(-0.5, "V"), short(999.99, "Hz"), short(12., "")), ("4.7 kΩ".into(), "100 nF".into(), "0 V".into(), "27.5 %".into(), "12.34 µA".into(), "-500 mV".into(), "1 kHz".into(), "12".into()));
    }
}
