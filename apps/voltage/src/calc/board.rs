//! On the board: how far apart conductors have to be, lines between two planes, pairs of lines, and what to do at the end of
//! a line. The single line on the outside is in the module above.

use super::{Calc, OUNCE, Out, PI, f, held, main, nearest, note, out, pick, short, strip, unsure, within, z};

/// The impedance of free space.
const FREE: f64 = 376.730_313;
const LIGHT: f64 = 299_792_458.;

/// IPC-2221C, table 6-1, in mm: a row for each voltage, a column for each place. Read from the table in KiCad's calculator,
/// pcb_calculator/calculator_panels/panel_electrical_spacing_ipc2221.cpp, on 21 December 2026, and not from the standard.
const SPACES: [(f64, [f64; 8]); 9] = [
    (15., [0.05, 0.1, 0.1, 0.075, 0.075, 0.13, 0.13, 0.13]),
    (30., [0.05, 0.1, 0.1, 0.075, 0.075, 0.13, 0.25, 0.25]),
    (50., [0.1, 0.64, 0.64, 0.3, 0.13, 0.13, 0.4, 0.8]),
    (100., [0.1, 0.64, 1.5, 0.3, 0.13, 0.13, 0.5, 1.]),
    (150., [0.2, 0.64, 3.2, 0.8, 0.4, 0.4, 0.8, 1.6]),
    (170., [0.2, 1.25, 3.2, 0.8, 0.4, 0.4, 0.8, 1.6]),
    (250., [0.2, 1.25, 6.4, 0.8, 0.4, 0.4, 0.8, 1.6]),
    (300., [0.2, 1.25, 12.5, 0.8, 0.4, 0.4, 0.8, 1.6]),
    (500., [0.25, 2.5, 12.5, 1.6, 0.8, 0.8, 1.5, 3.]),
];
/// For each volt above 500.
const MORE: [f64; 8] = [0.0025, 0.005, 0.025, 0.00305, 0.00305, 0.00305, 0.00305, 0.0061];

/// The least spacing in metres for a voltage at one of the eight places, counted from 0.
pub fn ipc_2221(volts: f64, place: usize) -> f64 {
    let mm = SPACES.iter().find(|r| volts <= r.0).map_or_else(|| SPACES[8].1[place] + (volts - 500.) * MORE[place], |r| r.1[place]);
    mm * 1e-3
}

pub const SPACING: Calc = Calc {
    id: "spacing",
    title: "Spacing of conductors",
    group: "Board",
    also: "clearance creepage voltage ipc 2221 high voltage isolation gap",
    fields: &[
        f("Voltage between them, peak", "V", 48.),
        pick("Where", &["Inner layer (B1)", "Outside, bare, to 3050 m (B2)", "Outside, bare, above 3050 m (B3)", "Outside, solder mask (B4)", "Outside, conformal coating (B5)", "Pins of parts, coated (A6)", "Pins of parts, bare, to 3050 m (A7)", "Pins of parts, bare, above 3050 m (A8)"]),
        f("Gap on your board", "m", 0.2e-3),
    ],
    how: "IPC-2221C, table 6-1. Above 500 V: the row of 500 V and a part for each volt more",
    work: spacing,
};

fn spacing(v: &[f64]) -> Result<Vec<Out>, String> {
    let (volts, place, gap) = (v[0], v[1] as usize - 1, v[2]);
    let need = ipc_2221(volts, place);
    let holds = within(need, gap);
    let say = if holds { format!("{} more than the table asks for", short((gap - need).max(0.), "m")) } else { format!("{} less than the table asks for", short(need - gap, "m")) };
    Ok(vec![
        note(main("At least", need, "m"), "From the table as KiCad's calculator has it. The standard itself was not opened"),
        held(out("Your gap", gap, "m"), holds, say),
        note(out("Your gap is enough up to", (0..=5000).rev().map(f64::from).find(|u| within(ipc_2221(*u, place), gap)).unwrap_or(0.), "V"), "Of the voltages up to 5000 V. This is spacing so that the board works. Creepage that protects a person from the mains goes by IEC 60664-1 or 62368-1, with the dirt and the material of the board, and is Not checked here"),
    ])
}

/// The mean of arithmetic and geometric, which gives the elliptic integrals: K(k) = pi / (2 agm(1, k')).
fn agm(mut a: f64, mut b: f64) -> f64 {
    for _ in 0..40 {
        (a, b) = ((a + b) / 2., (a * b).sqrt());
    }
    a
}

/// An impedance in air from a modulus: 30 pi K(k') / K(k), where k' is the other one.
fn elliptic(k: f64) -> f64 {
    let other = ((1. - k) * (1. + k)).max(1e-300).sqrt();
    30. * PI * agm(1., other) / agm(1., k)
}

/// A line in the middle between two planes, in air. `x` and `u` are thickness and width as parts of the distance of the
/// planes. Without a thickness it is exact (Cohn 1954), and with one it is Wheeler's formula of 1978.
pub fn stripline(u: f64, x: f64) -> f64 {
    if x <= 0. {
        return elliptic((PI * u / 2.).tanh());
    }
    let m = 2. / (1. + 2. * x / (3. * (1. - x)));
    let wider = x / (PI * (1. - x)) * (1. - 0.5 * ((x / (2. - x)).powi(2) + (0.0796 * x / (u + 1.1 * x)).powf(m)).ln());
    let r = 8. / PI / (u / (1. - x) + wider);
    30. * (1. + r / 2. * (r + (r * r + 6.27).sqrt())).ln()
}

/// Two lines side by side between two planes, in air: (even, odd). Cohn, 1955: exact without a thickness, and corrected by
/// the capacitance at the edges with one.
pub fn stripline_pair(u: f64, gap: f64, x: f64) -> (f64, f64) {
    let (a, b) = ((PI * u / 2.).tanh(), (PI * (u + gap) / 2.).tanh());
    let (even, odd) = (elliptic(a * b), elliptic(a / b));
    if x <= 0. {
        return (even, odd);
    }
    let edge = |x: f64| { let q = 1. / (1. - x); (2. * q * (q + 1.).ln() - if x > 0. { (q - 1.) * (q * q - 1.).ln() } else { 0. }) / PI };
    let (thin, thick) = (stripline(u, 0.), stripline(u, x));
    let more = edge(x) / edge(0.);
    let e = 1. / thick - more * (1. / thin - 1. / even);
    // He has one way for wide gaps and one for narrow ones. Both leave out some charge, so the one with more is the nearer.
    let wide = 1. / thick + more * (1. / odd - 1. / thin);
    let narrow = 1. / odd + (1. / thick - 1. / thin) - 2. / FREE * (edge(x) - edge(0.)) + 2. * x / (FREE * gap);
    let o = wide.max(narrow);
    (1. / e, 1. / o)
}

/// Two lines side by side on the outside over a plane: (even, odd). Kirschning and Jansen, 1984, at low frequency, as the
/// technical papers of Qucs give them. A thickness makes the lines wider, as for one line, and the two sides that face each
/// other are a capacitor in air: 2 t / s of e0 for each line, to the middle between them.
pub fn microstrip_pair(w: f64, s: f64, h: f64, t: f64, er: f64) -> (f64, f64) {
    let (u, g) = (w / h, s / h);
    let (ue, uo) = if t > 0. {
        let th = t / h;
        let coth = 1. / (6.517 * u).sqrt().tanh();
        let one = th / PI * (1. + 4. * std::f64::consts::E / (th * coth * coth)).ln();
        let wider = one * (1. + 1. / (er - 1.).max(0.).sqrt().cosh()) / 2.;
        let apart = 2. * th / (g * er);
        (u + wider * (1. - 0.5 * (-0.69 * wider / apart).exp()), u + wider)
    } else {
        (u, u)
    };
    let mean = (er + 1.) / 2.;
    let q2 = 1. + 0.7519 * g + 0.189 * g.powf(2.31);
    let q4 = |u: f64| {
        let q1 = 0.8695 * u.powf(0.194);
        let q3 = 0.1975 + (16.6 + (8.4 / g).powi(6)).powf(-0.387) + (g.powi(10) / (1. + (g / 3.4).powi(10))).ln() / 241.;
        2. * q1 / q2 / ((-g).exp() * u.powf(q3) + (2. - (-g).exp()) * u.powf(-q3))
    };
    let even = {
        let u = ue;
        let (z, e) = strip(u, 1., 0., er);
        let v = u * (20. + g * g) / (10. + g * g) + g * (-g).exp();
        let a = 1. + ((v.powi(4) + (v / 52.).powi(2)) / (v.powi(4) + 0.432)).ln() / 49. + (1. + (v / 18.1).powi(3)).ln() / 18.7;
        let b = 0.564 * ((er - 0.9) / (er + 3.)).powf(0.053);
        let own = mean + (er - 1.) / 2. * (1. + 10. / v).powf(-a * b);
        z * (e / own).sqrt() / (1. - z / 377. * e.sqrt() * q4(u))
    };
    let odd = {
        let u = uo;
        let (z, e) = strip(u, 1., 0., er);
        let a = 0.7287 * (e - mean) * (1. - (-0.179 * u).exp());
        let b = 0.747 * er / (0.15 + er);
        let c = b - (b - 0.207) * (-0.414 * u).exp();
        let d = 0.593 + 0.694 * (-0.562 * u).exp();
        let own = (mean + a - e) * (-c * g.powf(d)).exp() + e;
        let q5 = 1.794 + 1.14 * (1. + 0.638 / (g + 0.517 * g.powf(2.43))).ln();
        let q6 = 0.2305 + (g.powi(10) / (1. + (g / 5.8).powi(10))).ln() / 281.3 + (1. + 0.598 * g.powf(1.154)).ln() / 5.1;
        let q7 = (10. + 190. * g * g) / (1. + 82.3 * g.powi(3));
        let q8 = (-6.5 - 0.95 * g.ln() - (g / 0.15).powi(5)).exp();
        let q9 = q7.ln() * (q8 + 1. / 16.5);
        let q10 = q4(u) - q5 / q2 * u.powf(q6 * u.powf(-q9));
        let flat = z * (e / own).sqrt() / (1. - z / 377. * e.sqrt() * q10);
        let sides = 2. * t / s;
        FREE / ((FREE * own.sqrt() / flat + sides) * (FREE / (flat * own.sqrt()) + sides)).sqrt()
    };
    (even, odd)
}

/// The width between two others at which a falling impedance is the wanted one.
fn width(want: f64, mut a: f64, mut b: f64, of: impl Fn(f64) -> f64) -> Option<f64> {
    if !(of(b)..=of(a)).contains(&want) {
        return None;
    }
    for _ in 0..80 {
        let m = (a * b).sqrt();
        if of(m) > want { a = m } else { b = m }
    }
    Some((a * b).sqrt())
}

pub const STRIPLINE: Calc = Calc {
    id: "stripline",
    title: "Trace of 50 Ω on an inner layer",
    group: "Board",
    also: "stripline impedance controlled between planes",
    fields: &[f("Impedance", "Ω", 50.), f("From plane to plane", "m", 0.5e-3), f("Copper", "oz", 0.5), f("Dielectric constant", "", 4.3)],
    how: "Wheeler 1978, for a line in the middle between two planes, with the thickness of the copper",
    work: inside,
};

fn inside(v: &[f64]) -> Result<Vec<Out>, String> {
    let [want, b, oz, er] = [v[0], v[1], v[2], v[3]];
    if er < 1. {
        return Err("The dielectric constant is never below 1".into());
    }
    let t = oz * OUNCE;
    if t > b / 4. {
        return Err("The copper is more than a quarter of the space between the planes".into());
    }
    let of = |w: f64, b: f64| stripline(w / b, t / b) / er.sqrt();
    let w = width(want, b * 0.02, b * 6., |w| of(w, b)).ok_or("No width between these planes gives that impedance")?;
    Ok(vec![
        note(main("Width", w, "m"), "In the middle between two whole planes. Nearer to one of them the impedance is lower"),
        out("Impedance", of(w, b), "Ω"),
        out("With 10 % off in the making, from", of(w * 1.1, b * 0.9), "Ω"),
        out("to", of(w * 0.9, b * 1.1), "Ω"),
        out("Time for a metre", er.sqrt() / LIGHT, "s"),
    ])
}

fn pair_rows(w: f64, s: f64, of: impl Fn(f64, f64) -> (f64, f64)) -> Vec<Out> {
    let (even, odd) = of(w, 1.);
    vec![
        main("Width of each", w, "m"),
        out("From the middle of one to the other", w + s, "m"),
        out("Impedance between the two", 2. * odd, "Ω"),
        out("With 10 % off in the making, from", 2. * of(w * 1.1, 0.9).1, "Ω"),
        out("to", 2. * of(w * 0.9, 1.1).1, "Ω"),
        out("Each by itself, both driven alike (even)", even, "Ω"),
        note(out("Both together to the plane (common)", even / 2., "Ω"), "What a common mode choke or a termination to the middle sees"),
    ]
}

pub const PAIR: Calc = Calc {
    id: "pair",
    title: "Differential pair",
    group: "Board",
    also: "microstrip coupled usb ethernet lvds hdmi 90 100 ohm impedance controlled",
    fields: &[f("Impedance between the two", "Ω", 90.), f("Gap between the two", "m", 0.15e-3), f("Height over the plane", "m", 0.2e-3), f("Copper", "oz", 1.), f("Dielectric constant", "", 4.3)],
    how: "Kirschning and Jansen 1984 for the odd mode, two times, with the sides of the copper",
    work: pair,
};

fn pair(v: &[f64]) -> Result<Vec<Out>, String> {
    let [want, s, h, oz, er] = [v[0], v[1], v[2], v[3], v[4]];
    if er < 1. {
        return Err("The dielectric constant is never below 1".into());
    }
    let t = oz * OUNCE;
    let of = |w: f64, k: f64| microstrip_pair(w, s, h * k, t, er);
    let w = width(want, h * 0.1, h * 10., |w| 2. * of(w, 1.).1).ok_or("No width from a tenth of the height to ten times of it gives that impedance. Change the gap or the height")?;
    let mut o = pair_rows(w, s, of);
    let g = s / h;
    o[0] = if !(0.1..=10.).contains(&g) || er > 18. {
        unsure(o[0].clone(), "The formula was proven for a gap from a tenth of the height to ten times of it, and up to a dielectric constant of 18")
    } else if t > s / 2. {
        unsure(o[0].clone(), "The copper is thicker than half of the gap, and the formula treats its thickness as a small addition")
    } else {
        note(o[0].clone(), "On the outside, over a whole plane, without solder mask. Let the board maker confirm it: they know their stack")
    };
    Ok(o)
}

pub const PAIR_INSIDE: Calc = Calc {
    id: "pair-inside",
    title: "Differential pair on an inner layer",
    group: "Board",
    also: "stripline coupled usb pcie lvds 85 90 100 ohm impedance controlled",
    fields: &[f("Impedance between the two", "Ω", 90.), f("Gap between the two", "m", 0.2e-3), f("From plane to plane", "m", 0.5e-3), f("Copper", "oz", 0.5), f("Dielectric constant", "", 4.3)],
    how: "Cohn 1955 for the odd mode, two times, with the thickness of the copper",
    work: pair_inside,
};

fn pair_inside(v: &[f64]) -> Result<Vec<Out>, String> {
    let [want, s, b, oz, er] = [v[0], v[1], v[2], v[3], v[4]];
    if er < 1. {
        return Err("The dielectric constant is never below 1".into());
    }
    let t = oz * OUNCE;
    if t > b / 4. {
        return Err("The copper is more than a quarter of the space between the planes".into());
    }
    let of = |w: f64, k: f64| { let b = b * k; let (e, o) = stripline_pair(w / b, s / b, t / b); (e / er.sqrt(), o / er.sqrt()) };
    let w = width(want, b * 0.05, b * 5., |w| 2. * of(w, 1.).1).ok_or("No width between these planes gives that impedance. Change the gap or the distance of the planes")?;
    let mut o = pair_rows(w, s, of);
    // Where the formulas were held against the charges on the copper: the odd mode, and so the width, to 2 % in all of it, and
    // the even mode only for the wider lines.
    let (u, g, x) = (w / b, s / b, t / b);
    let known = u <= 2. && (0.05..=1.).contains(&g) && x <= 0.1;
    o[0] = if known && u >= 0.2 {
        note(o[0].clone(), "In the middle between two whole planes. Let the board maker confirm it: they know their stack")
    } else {
        unsure(o[0].clone(), "It is known to 2 % for a width from 0.2 to 2, a gap from 0.05 to 1 and copper up to 0.1 of the distance between the planes")
    };
    if !(known && u >= 0.35) {
        for r in &mut o[5..] {
            *r = unsure(r.clone(), "It is known to 2 % for a width from 0.35 to 2, a gap from 0.05 to 1 and copper up to 0.1 of the distance between the planes");
        }
    }
    Ok(o)
}

pub const TERMINATION: Calc = Calc {
    id: "termination",
    title: "End of a fast line",
    group: "Board",
    also: "termination reflection coefficient series parallel ringing overshoot transmission line rise time critical length",
    fields: &[f("Impedance of the line", "Ω", 50.), z("Resistance of the driver", "Ω", 20.), f("Resistance of the receiver", "Ω", 1e6), f("Driver switches by", "V", 3.3), f("Rise time", "s", 1e-9), f("Length", "m", 0.1), f("Dielectric constant the wave sees", "", 3.2)],
    how: "reflection = (Z − Z0) / (Z + Z0),  delay = length · √ε / c,  series R = Z0 − driver",
    work: termination,
};

fn termination(v: &[f64]) -> Result<Vec<Out>, String> {
    let [z0, driver, load, volts, rise, long, er] = [v[0], v[1], v[2], v[3], v[4], v[5], v[6]];
    if er < 1. {
        return Err("The dielectric constant is never below 1".into());
    }
    let slow = er.sqrt() / LIGHT;
    let delay = slow * long;
    let back = |z: f64| (z - z0) / (z + z0);
    let (at_load, at_driver) = (back(load), back(driver));
    let (sixth, full) = (rise / (6. * slow), rise / (2. * slow));
    let sent = volts * z0 / (z0 + driver);
    let rest = volts * load / (load + driver);
    // Without a resistor the first wave stands at its full height at the receiver only when the echo comes back after the edge.
    let first = sent * (1. + at_load);
    let mut o = vec![
        note(main("It is a line from", sixth, "m"), if long > sixth { "Yours is longer, so terminate it. A sixth of the rise time, one way" } else { "Yours is shorter: for this edge it is only a wire, and needs nothing" }),
        if driver < z0 {
            note(main("Resistor at the driver, in series", nearest(z0 - driver, 24), "Ω"), format!("Worked out {}. One receiver at the far end, and no current at rest", short(z0 - driver, "Ω")))
        } else {
            note(main("Resistor at the driver, in series", 0., "Ω"), "None: the driver is already as weak as the line")
        },
        note(main("Or at the receiver, to ground", nearest(z0, 24), "Ω"), format!("The driver then gives {} all the time it is high, and the receiver sees {}", short(volts / (driver + z0), "A"), short(sent, "V"))),
        note(out("Comes back from the receiver", at_load * 100., "%"), "Of the wave that arrives, when nothing is done. 100 % is an open end, and -100 % a short one"),
        out("Comes back from the driver", at_driver * 100., "%"),
        note(out("First step at the receiver", first, "V"), if long >= full { "With nothing done. The line is long enough for all of it" } else { "With nothing done, on a long line. On yours the echo comes back within the edge, so it is less" }),
        note(out("Where it comes to rest", rest, "V"), format!("The first step is {:.0} % of it", first / rest * 100.)),
        out("Delay of the line", delay, "s"),
    ];
    o.push(note(out("All of the ringing from", full, "m"), "Here there and back takes as long as the edge"));
    Ok(o)
}
