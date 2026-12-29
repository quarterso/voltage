//! Active filters of the second order with one op amp: Sallen-Key and multiple feedback, low pass and high pass, out of
//! parts that can be bought. What comes out is worked out again from those parts, so the rounding is seen.
//!
//! With w0 = 2 pi f0 every one of the four has the lower line s^2/w0^2 + s/(Q w0) + 1. The parts follow from it:
//!
//! - Sallen-Key low pass: 1/w0^2 = R1 R2 C1 C2, 1/(Q w0) = C2 (R1 + R2) + R1 C1 (1 - K)
//! - Sallen-Key high pass: 1/w0^2 = R1 R2 C1 C2, 1/(Q w0) = R1 (C1 + C2) + R2 C2 (1 - K)
//! - multiple feedback low pass: 1/w0^2 = R2 R3 C1 C2, 1/(Q w0) = C1 (R2 + R3 + R2 R3 / R1), gain R2 / R1
//! - multiple feedback high pass: 1/w0^2 = R1 R2 C2 C3, 1/(Q w0) = R1 (C1 + C2 + C3), gain C1 / C2
//!
//! The low passes and the tables of Q are in Texas Instruments SLOA049D, "Active Low-Pass Filter Design".

use super::{Calc, Out, PI, f, main, note, only, out, pick, series, tidy, unsure};

pub const FILTER: Calc = Calc {
    id: "filter",
    title: "Active filter",
    group: "Signals",
    also: "sallen key multiple feedback mfb low pass high pass butterworth bessel chebyshev op amp second order anti alias",
    fields: &[
        pick("Circuit", &["Sallen-Key", "Multiple feedback"]),
        pick("Passes", &["Low", "High"]),
        pick("Shape", &["Butterworth", "Bessel", "Chebyshev 0.5 dB", "Chebyshev 1 dB", "Chebyshev 3 dB", "By its Q"]),
        only(f("Q", "", 0.7071), 2, 6),
        f("Corner", "Hz", 1e3),
        f("Gain", "", 1.),
        f("Resistors near", "Ω", 10e3),
        pick("Capacitors", &["E12", "E24"]),
    ],
    how: "H = K / (s²/ω0² + s/(Q · ω0) + 1), K · s²/ω0² above for a high pass",
    work: filter,
};

/// How far above f0 a low pass is 3 dB below its gain at rest, as a part of f0. A high pass is there at f0 divided by it.
pub fn three_db(q: f64) -> f64 {
    let a = 1. - 1. / (2. * q * q);
    (a + a.hypot(1.)).sqrt()
}

/// Chebyshev of the second order: f0 as a part of the end of the ripple, and Q.
pub fn chebyshev(ripple_db: f64) -> (f64, f64) {
    let e = (10f64.powf(ripple_db / 10.) - 1.).sqrt();
    let a = (1. / e).asinh() / 2.;
    let f0 = ((2. * a).cosh() / 2.).sqrt();
    (f0, f0 / (2f64.sqrt() * a.sinh()))
}

/// The Q of a shape, by its place in the list.
fn q_of(shape: usize, own: f64) -> f64 {
    match shape {
        1 => 0.5f64.sqrt(),
        2 => 1. / 3f64.sqrt(),
        3 => chebyshev(0.5).1,
        4 => chebyshev(1.).1,
        5 => chebyshev(3.).1,
        _ => own,
    }
}

/// The nearest value of E96, without going through the whole list.
fn e96(v: f64) -> f64 {
    let ten = 10f64.powf(v.log10().floor());
    let i = ((v / ten).log10() * 96.).round();
    [i - 1., i, i + 1.].into_iter().map(|i| (10f64.powf(i / 96.) * 100.).round() / 100. * ten).min_by(|a, b| (a / v).ln().abs().total_cmp(&(b / v).ln().abs())).unwrap_or(v)
}

/// The two roots of a x^2 + b x + c, those above nothing.
fn roots(a: f64, b: f64, c: f64) -> impl Iterator<Item = f64> {
    let d = (b * b - 4. * a * c).sqrt();
    let all = if a == 0. { [-c / b, f64::NAN] } else { [(-b + d) / (2. * a), (-b - d) / (2. * a)] };
    all.into_iter().filter(|x| x.is_finite() && *x > 0.)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    KeyLow,
    KeyHigh,
    FeedbackLow,
    FeedbackHigh,
}

/// The parts of one filter. R3 and C3 are there only in the circuits that have them, and are 0 otherwise.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Parts {
    pub kind: Kind,
    pub r: [f64; 3],
    pub c: [f64; 3],
    /// For a Sallen-Key with a gain above 1: the resistor to ground and the one to the output.
    pub gain_r: Option<(f64, f64)>,
}

impl Parts {
    /// f0, Q and the size of the gain in the band that passes.
    pub fn gives(&self) -> (f64, f64, f64) {
        let ([r1, r2, r3], [c1, c2, c3]) = (self.r, self.c);
        let k = self.gain_r.map_or(1., |(g, f)| 1. + f / g);
        let (square, one, gain) = match self.kind {
            Kind::KeyLow => (r1 * r2 * c1 * c2, c2 * (r1 + r2) + r1 * c1 * (1. - k), k),
            Kind::KeyHigh => (r1 * r2 * c1 * c2, r1 * (c1 + c2) + r2 * c2 * (1. - k), k),
            Kind::FeedbackLow => (r2 * r3 * c1 * c2, c1 * (r2 + r3 + r2 * r3 / r1), r2 / r1),
            Kind::FeedbackHigh => (r1 * r2 * c2 * c3, r1 * (c1 + c2 + c3), c1 / c2),
        };
        (1. / (2. * PI * square.sqrt()), square.sqrt() / one, gain)
    }
}

/// The exact resistors for f0, Q and a gain with these capacitors, every way there is.
fn resistors(kind: Kind, f0: f64, q: f64, gain: f64, c: [f64; 3]) -> Vec<[f64; 3]> {
    let w = 2. * PI * f0;
    let (one, [c1, c2, c3]) = (1. / (q * w), c);
    match kind {
        Kind::KeyLow => {
            let p = 1. / (w * w * c1 * c2);
            roots(c2 + c1 * (1. - gain), -one, c2 * p).map(|r1| [r1, p / r1, 0.]).collect()
        }
        Kind::KeyHigh => {
            let p = 1. / (w * w * c1 * c2);
            roots(c1 + c2, -one, (1. - gain) * c2 * p).map(|r1| [r1, p / r1, 0.]).collect()
        }
        Kind::FeedbackLow => {
            let p = 1. / (w * w * c1 * c2);
            roots(1., -one / c1, p * (1. + gain)).map(|r2| [r2 / gain, r2, p / r2]).collect()
        }
        Kind::FeedbackHigh => {
            let r1 = one / (c1 + c2 + c3);
            vec![[r1, 1. / (w * w * c2 * c3 * r1), 0.]]
        }
    }
}

/// The best parts for f0, Q and a gain: E96 resistors, and capacitors of E12 or E24 between 10 pF and 10 µF.
pub fn design(kind: Kind, f0: f64, q: f64, gain: f64, near: f64, caps: usize) -> Option<Parts> {
    // A Sallen-Key gets its gain first, since its Q hangs on it.
    let gain_r = (matches!(kind, Kind::KeyLow | Kind::KeyHigh) && gain > 1.).then(|| {
        (0..96).map(|i| { let g = e96(near) / 10f64.powf(f64::from(i) / 96.); let g = e96(g); (g, e96(g * (gain - 1.))) })
            .min_by(|a, b| { let off = |x: &(f64, f64)| ((1. + x.1 / x.0) / gain).ln().abs() + 1e-3 * (x.0 / near).ln().abs(); off(a).total_cmp(&off(b)) })
            .unwrap_or((near, near * (gain - 1.)))
    });
    let real = gain_r.map_or(gain, |(g, f)| 1. + f / g);
    let middle = 1. / (2. * PI * f0 * near);
    let low = (middle / 40.).max(9.99e-12);
    let high = (middle * 40.).min(10.01e-6);
    let made: Vec<f64> = (-12..=-5).flat_map(|d| series(caps).into_iter().map(move |s| s * 10f64.powi(d))).filter(|c| (low..=high).contains(c)).collect();
    let mut best: Option<(f64, Parts)> = None;
    for &a in &made {
        for &b in &made {
            let c = match kind {
                // The second and the third are the same here, and the first makes the gain.
                Kind::FeedbackHigh => [a, b, a],
                _ => [a, b, 0.],
            };
            if kind == Kind::FeedbackHigh && (a / b / gain).ln().abs() > 0.2 {
                continue;
            }
            for r in resistors(kind, f0, q, real, c) {
                let used = if kind == Kind::FeedbackLow { 3 } else { 2 };
                if r[..used].iter().any(|r| !(near / 30. ..=near * 30.).contains(r)) {
                    continue;
                }
                let parts = Parts { kind, r: r.map(|r| if r > 0. { e96(r) } else { 0. }), c, gain_r };
                let (f, k, g) = parts.gives();
                if !(k > 0. && k.is_finite()) {
                    continue;
                }
                // The numbers asked for come first. Then resistors of the size asked for, and capacitors that are not far apart.
                let size = r[..used].iter().map(|r| (r / near).ln().abs()).sum::<f64>() / used as f64;
                let off = (f / f0).ln().abs() + (k / q).ln().abs() + (g / gain).ln().abs() + 4e-3 * size + 1e-3 * (a / b).ln().abs();
                if best.as_ref().is_none_or(|(o, _)| off < *o) {
                    best = Some((off, parts));
                }
            }
        }
    }
    best.map(|(_, p)| Parts { r: p.r.map(tidy), c: p.c.map(tidy), gain_r: p.gain_r.map(|(g, f)| (tidy(g), tidy(f))), ..p })
}

fn filter(v: &[f64]) -> Result<Vec<Out>, String> {
    let (key, low, shape) = (v[0] == 1., v[1] == 1., v[2] as usize);
    let [q, corner, gain, near] = [q_of(shape, v[3]), v[4], v[5], v[6]];
    let kind = match (key, low) {
        (true, true) => Kind::KeyLow,
        (true, false) => Kind::KeyHigh,
        (false, true) => Kind::FeedbackLow,
        (false, false) => Kind::FeedbackHigh,
    };
    if key && gain < 1. {
        return Err("A Sallen-Key filter has a gain of 1 or more. Take multiple feedback, or a divider before it".into());
    }
    if q > 20. {
        return Err("One op amp does not hold a Q above 20: every part would have to be better than 1 %".into());
    }
    // The corner is where 3 dB are lost. With a Q of one's own it is f0, since that is what a table of stages gives.
    let ratio = |q: f64| if low { three_db(q) } else { 1. / three_db(q) };
    let f0 = if shape == 6 { corner } else { corner / ratio(q) };
    let p = design(kind, f0, q, gain, near, if v[7] == 1. { 12 } else { 24 })
        .ok_or("No capacitors from 10 pF to 10 µF fit. Change the size of the resistors, or take a lower gain or Q")?;
    let (got, k, g) = p.gives();
    let ([r1, r2, r3], [c1, c2, c3]) = (p.r, p.c);
    let mut o = match kind {
        Kind::KeyLow => vec![
            main("R1, from the input to the middle", r1, "Ω"),
            main("R2, from the middle to the plus input", r2, "Ω"),
            main("C1, from the middle to the output", c1, "F"),
            main("C2, from the plus input to ground", c2, "F"),
        ],
        Kind::KeyHigh => vec![
            main("C1, from the input to the middle", c1, "F"),
            main("C2, from the middle to the plus input", c2, "F"),
            main("R1, from the middle to the output", r1, "Ω"),
            main("R2, from the plus input to ground", r2, "Ω"),
        ],
        Kind::FeedbackLow => vec![
            main("R1, from the input to the middle", r1, "Ω"),
            main("R2, from the middle to the output", r2, "Ω"),
            main("R3, from the middle to the minus input", r3, "Ω"),
            main("C1, from the minus input to the output", c1, "F"),
            main("C2, from the middle to ground", c2, "F"),
        ],
        Kind::FeedbackHigh => vec![
            main("C1, from the input to the middle", c1, "F"),
            main("C2, from the middle to the output", c2, "F"),
            main("C3, from the middle to the minus input", c3, "F"),
            main("R1, from the middle to ground", r1, "Ω"),
            main("R2, from the minus input to the output", r2, "Ω"),
        ],
    };
    match p.gain_r {
        Some((rg, rf)) => o.extend([main("Rg, from the minus input to ground", rg, "Ω"), main("Rf, from the minus input to the output", rf, "Ω")]),
        None if key => o[0].note = Some("The output goes straight to the minus input".into()),
        None => o[0].note = Some("The plus input goes to ground, or to half the supply. The output is upside down".into()),
    }
    let far = |a: f64, b: f64| format!("{:+.2} % from what you want", (a / b - 1.) * 100.);
    let turns = got * ratio(k);
    let peak = if k > 0.5f64.sqrt() { 20. * (k / (1. - 1. / (4. * k * k)).sqrt()).log10() } else { 0. };
    let (noise, fast) = (if key { g } else { 1. + g }, 100. * got * k.max(1.));
    o.extend([
        note(out("Corner with these parts", turns, "Hz"), if shape == 6 { "Where 3 dB are lost. Your corner is f0, the next line".to_string() } else { format!("Where 3 dB are lost. {}", far(turns, corner)) }),
        note(out("f0 with these parts", got, "Hz"), far(got, f0)),
        note(out("Q with these parts", k, ""), far(k, q)),
        if (g / gain - 1.).abs() <= 0.01 { note(out("Gain with these parts", g, ""), far(g, gain)) } else { unsure(out("Gain with these parts", g, ""), format!("{}, so this is not the gain you asked for. {}", far(g, gain), if kind == Kind::FeedbackHigh && v[7] == 1. { "It is the ratio of two capacitors: E24 comes closer" } else { "No values that are made come closer with resistors of this size" })) },
        note(out("Rises above the flat part by", peak, "dB"), if peak > 0.01 { "Just inside the corner" } else { "It does not rise" }),
        note(out("Corner may move by", (1. / (0.99 * 0.95) - 1.) * 100., "%"), "With 1 % resistors and 5 % capacitors, C0G or film. X7R moves far more"),
        note(out("Op amp needs a gain-bandwidth of", noise * fast, "Hz"), if low { "A rule of thumb: a hundred times what the circuit uses at its corner" } else { "A rule of thumb for the corner. Above it, the gain ends where the op amp does" }),
        note(out("Slew rate for each volt of peak output", 2. * PI * turns * 1e-6, "V/µs"), "At the corner"),
    ]);
    Ok(o)
}
