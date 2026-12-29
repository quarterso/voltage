//! The sums of the radio bench: matching with two parts, a coplanar line over ground, and a link from its noise figure.

use std::f64::consts::PI;

use super::{held, main, nearest, note, out, short, Out};

const LIGHT: f64 = 299_792_458.;

/// One of the two parts, by its reactance or its susceptance.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Part {
    Coil(f64),
    Cap(f64),
    None,
}

impl Part {
    /// In series, from its reactance in ohms.
    fn series(x: f64, w: f64) -> Part {
        if x > 0. { Part::Coil(x / w) } else if x < 0. { Part::Cap(-1. / (w * x)) } else { Part::None }
    }

    /// In parallel, from its susceptance in siemens.
    fn parallel(b: f64, w: f64) -> Part {
        if b > 0. { Part::Cap(b / w) } else if b < 0. { Part::Coil(-1. / (w * b)) } else { Part::None }
    }

    fn real(self) -> Part {
        match self { Part::Coil(l) => Part::Coil(nearest(l, 24)), Part::Cap(c) => Part::Cap(nearest(c, 24)), Part::None => Part::None }
    }

    /// The reactance at this frequency. None when there is no part.
    fn reactance(self, w: f64) -> Option<f64> {
        match self { Part::Coil(l) => Some(w * l), Part::Cap(c) => Some(-1. / (w * c)), Part::None => None }
    }
}

type Z = (f64, f64);

fn inverse(z: Z) -> Z {
    let d = z.0 * z.0 + z.1 * z.1;
    (z.0 / d, -z.1 / d)
}

/// The two pairs of susceptance and reactance that bring `far` to the conjugate of `near`: the parallel part is across
/// `far`, the series part goes to `near`. None when the resistance of `near` is above what the parallel part can make.
fn pairs(near: Z, far: Z) -> Option<[(f64, f64); 2]> {
    let y = inverse(far);
    let square = y.0 / near.0 - y.0 * y.0;
    // A load that has the right resistance already comes out as a hair below 0.
    if square < -1e-12 * y.0 * y.0 {
        return None;
    }
    let root = square.max(0.).sqrt();
    let one = |b: f64| (b - y.1, b / (y.0 * y.0 + b * b) - near.1);
    Some([one(root), one(-root)])
}

/// How much comes back, in dB, with these parts in place.
fn back(near: Z, far: Z, parallel: Part, series: Part, w: f64) -> f64 {
    let y = inverse(far);
    let z = inverse((y.0, y.1 + parallel.reactance(w).map_or(0., |x| -1. / x)));
    let z = (z.0, z.1 + series.reactance(w).unwrap_or(0.));
    let up = (z.0 - near.0).hypot(z.1 + near.1);
    let down = (z.0 + near.0).hypot(z.1 + near.1);
    -20. * (up / down).max(1e-10).log10()
}

const NAMES: [[&str; 5]; 2] = [
    ["First way: series coil", "First way: series capacitor", "First way: parallel coil", "First way: parallel capacitor", "First way: return loss with real parts"],
    ["Second way: series coil", "Second way: series capacitor", "Second way: parallel coil", "Second way: parallel capacitor", "Second way: return loss with real parts"],
];

pub(super) fn lmatch(v: &[f64]) -> Result<Vec<Out>, String> {
    let (w, source, load) = (2. * PI * v[0], (v[1], v[2]), (v[3], v[4]));
    // The parallel part goes across the higher resistance. That always works, and the other way round only sometimes.
    let at_load = load.0 >= source.0;
    let (near, far) = if at_load { (source, load) } else { (load, source) };
    let all = pairs(near, far).ok_or("These numbers do not go together")?;
    let tiny = 1e-9 * near.0.max(far.0);
    let mut o = vec![];
    for (i, (b, x)) in all.into_iter().enumerate() {
        let parallel = if b.abs() * far.0.max(1.) < 1e-9 { Part::None } else { Part::parallel(b, w) };
        let series = if x.abs() < tiny { Part::None } else { Part::series(x, w) };
        if (parallel, series) == (Part::None, Part::None) {
            return Ok(vec![note(main("Parts it needs", 0., ""), "The two are matched already")]);
        }
        for (part, names, place) in [(parallel, &NAMES[i][2..4], if at_load { "Across the load" } else { "Across the source" }), (series, &NAMES[i][..2], if at_load { "To the source" } else { "To the load" })] {
            let (name, value, unit) = match part { Part::Coil(l) => (names[0], l, "H"), Part::Cap(c) => (names[1], c, "F"), Part::None => continue };
            o.push(note(main(name, value, unit), format!("{place}. The nearest one that is made is {} (E24)", short(nearest(value, 24), unit))));
        }
        o.push(note(out(NAMES[i][4], back(near, far, parallel.real(), series.real(), w), "dB"), "With parts that lose nothing, at this one frequency"));
        // With equal resistances both ways are the same one.
        if all_same(&all) {
            break;
        }
    }
    if pairs(far, near).is_some_and(|p| !all_same(&p)) && (near.0 / far.0 - 1.).abs() > 1e-9 {
        o.push(note(out("More ways", 2., ""), if at_load { "The parallel part can also go across the source" } else { "The parallel part can also go across the load" }));
    }
    Ok(o)
}

/// The ways of the match on a Smith chart around the resistance of the source: from the load, over the two parts, to the
/// impedance that the source wants to see. The parts are the exact ones, not the nearest that are made.
pub(super) fn ways(v: &[f64]) -> Result<Vec<crate::smith::Line>, String> {
    use crate::smith::{ohms, reflection, Line};
    let (source, load) = ((v[1], v[2]), (v[3], v[4]));
    let at_load = load.0 >= source.0;
    let (near, far) = if at_load { (source, load) } else { (load, source) };
    let all = pairs(near, far).ok_or("These numbers do not go together")?;
    const STEPS: usize = 60;
    let mut lines = vec![];
    for (i, (b, x)) in all.iter().enumerate() {
        // `part` of the parallel part and `more` of the series part are in place, seen from the load.
        let parallel = |z: Z, part: f64| { let y = inverse(z); inverse((y.0, y.1 + b * part)) };
        let series = |z: Z, part: f64| (z.0, z.1 + x * part);
        let steps = |f: &dyn Fn(f64) -> Z| (0..=STEPS).map(|k| f(k as f64 / STEPS as f64)).collect::<Vec<_>>();
        let first = if at_load { steps(&|p| parallel(load, p)) } else { steps(&|p| series(load, p)) };
        let mid = first[STEPS];
        let second = if at_load { steps(&|p| series(mid, p)) } else { steps(&|p| parallel(mid, p)) };
        let z: Vec<Z> = first.into_iter().chain(second.into_iter().skip(1)).collect();
        let marks = vec![(0, format!("load {}", ohms(load))), (STEPS, ohms(mid)), (2 * STEPS, "match".to_string())];
        lines.push(Line { name: format!("{} way: the {} part first, from the load", if i == 0 { "First" } else { "Second" }, if at_load { "parallel" } else { "series" }), points: z.iter().map(|z| reflection(*z, source.0)).collect(), marks });
        if all_same(&all) {
            break;
        }
    }
    Ok(lines)
}

fn all_same(p: &[(f64, f64); 2]) -> bool {
    let near = |a: f64, b: f64| (a - b).abs() <= 1e-9 * a.abs().max(b.abs()).max(1e-12);
    near(p[0].0, p[1].0) && near(p[0].1, p[1].1)
}

/// The complete elliptic integral of the first kind for a modulus and its complement, by the arithmetic-geometric mean.
/// `other` is √(1 − k²), given and not worked out, so that a modulus near 1 loses no digits.
fn elliptic(other: f64) -> f64 {
    let (mut a, mut b) = (1f64, other);
    for _ in 0..60 {
        if (a - b).abs() <= 1e-15 * a {
            break;
        }
        (a, b) = ((a + b) / 2., (a * b).sqrt());
    }
    PI / (2. * a)
}

/// Impedance and effective dielectric constant of a coplanar line of thin copper with ground beside it and below it.
pub(super) fn coplanar(w: f64, s: f64, h: f64, er: f64) -> (f64, f64) {
    let wide = w + 2. * s;
    let k = w / wide;
    let kc = ((wide - w) * (wide + w)).sqrt() / wide;
    let (a, b) = (PI * w / (4. * h), PI * wide / (4. * h));
    let k1 = a.tanh() / b.tanh();
    // 1 − tanh²a / tanh²b, written so that it stays above 0 for a line that is wide against the board.
    let k1c = ((b - a).sinh() * (b + a).sinh()).sqrt() / (a.cosh() * b.sinh());
    let (top, below) = (elliptic(kc) / elliptic(k), elliptic(k1c) / elliptic(k1));
    let e = (top + er * below) / (top + below);
    (60. * PI / e.sqrt() / (top + below), e)
}

pub(super) fn cpwg(v: &[f64]) -> Result<Vec<Out>, String> {
    let [w, s, h, er, hz, phase] = [v[0], v[1], v[2], v[3], v[4], v[5]];
    if er < 1. {
        return Err("The dielectric constant is never below 1".into());
    }
    if PI * (w + 2. * s) / (4. * h) > 300. {
        return Err("The line is far too wide for this height".into());
    }
    let (z, e) = coplanar(w, s, h, er);
    let wave = LIGHT / (hz * e.sqrt());
    let o = note(main("Impedance", z, "Ω"), "For thin copper without solder mask. Real copper and mask take off a few ohms");
    Ok(vec![
        o,
        main("Length for this phase", wave * phase / 360., "m"),
        out("Effective dielectric constant", e, ""),
        note(out("Wavelength on the line", wave, "m"), if w + 2. * s > wave / 10. { "The line with its gaps is wider than a tenth of this, so other modes can travel too" } else { "Put vias beside the gaps, closer than a tenth of this" }),
        out("Time for a metre", e.sqrt() / LIGHT, "s"),
    ])
}

pub(super) fn budget(v: &[f64]) -> Result<Vec<Out>, String> {
    let [hz, far, send, gains, losses, figure, wide, snr] = [v[0], v[1], v[2], v[3], v[4], v[5], v[6], v[7]];
    if losses < 0. || figure < 0. {
        return Err("Losses and a noise figure are not below 0 dB".into());
    }
    // k · 290 K in milliwatts for each hertz: −173.98 dBm.
    let floor = 10. * (1.380_649e-23 * 290. * 1e3 * wide).log10() + figure;
    let hear = floor + snr;
    let lost = 20. * (4. * PI * far * hz / LIGHT).log10();
    let got = send + gains - losses - lost;
    let spare = got - hear;
    let o = main("To spare", spare, "dB");
    // The spare is a difference of numbers of about 100 dB, so at 0 it carries their rounding and not its own: a few parts in
    // 10^16 of them. It is short only when it is below 0 by more than a part in 10^12 of the largest term that went into it.
    let terms = [send, gains, losses, lost, floor, snr].iter().fold(0f64, |a, v| a.max(v.abs()));
    Ok(vec![
        // A link that falls short is a fail, and says so in its exit code: an agent reads that, and not the note.
        if spare < -1e-12 * terms { held(o, false, "It does not reach that far") } else if spare < 10. { note(o, "Too little: want 10 dB in the open, and 20 dB between houses and trees") } else { o },
        note(main("Sensitivity", hear, "dBm"), "The weakest signal that still has the signal over noise it needs"),
        out("Noise in the receiver", floor, "dBm"),
        out("What arrives", got, "dBm"),
        out("Lost on the way", lost, "dB"),
        note(out("Reaches, with nothing to spare", far * 10f64.powf(spare / 20.), "m"), "In the open, with both antennas in sight of each other"),
    ])
}

#[cfg(test)]
mod tests {
    use super::super::Calc;
    use super::*;

    fn go(id: &str, v: &[f64]) -> Vec<Out> {
        Calc::find(id).unwrap().run(v).unwrap()
    }

    fn near(a: f64, b: f64, part: f64) {
        assert!((a / b - 1.).abs() <= part, "{a} is not {b}");
    }

    fn named(o: &[Out], name: &str) -> f64 {
        o.iter().find(|o| o.name == name).unwrap_or_else(|| panic!("no {name} in {o:?}")).value
    }

    /// 200 − j100 Ω to 100 Ω at 500 MHz: Pozar, Microwave Engineering, example 5.1. The book reads 0.92 pF with 38.8 nH and
    /// 2.61 pF with 46.1 nH off a Smith chart (from memory, not opened). The calculator at calcengines.com gives 0.9228 pF
    /// with 38.98 nH and 2.599 pF with 46.14 nH (read in a search result on 2026-12-21, the page was not opened).
    #[test]
    fn a_match_that_is_in_a_book() {
        let o = go("lmatch", &[500e6, 100., 0., 200., -100.]);
        near(named(&o, "First way: parallel capacitor"), 0.9228e-12, 1e-3);
        near(named(&o, "First way: series coil"), 38.98e-9, 1e-3);
        near(named(&o, "Second way: parallel coil"), 46.14e-9, 1e-3);
        near(named(&o, "Second way: series capacitor"), 2.599e-12, 1e-3);
    }

    /// Worked out by hand: 50 Ω to 200 Ω has Q = √3, so the series part is 50 · √3 Ω and the parallel one 200 / √3 Ω.
    #[test]
    fn a_match_by_q_and_the_same_one_turned_round() {
        let w = 2. * PI * 100e6;
        let up = go("lmatch", &[100e6, 50., 0., 200., 0.]);
        let down = go("lmatch", &[100e6, 200., 0., 50., 0.]);
        for o in [&up, &down] {
            near(named(o, "First way: series coil"), 50. * 3f64.sqrt() / w, 1e-9);
            near(named(o, "First way: parallel capacitor"), 3f64.sqrt() / 200. / w, 1e-9);
            near(named(o, "Second way: series capacitor"), 1. / (50. * 3f64.sqrt() * w), 1e-9);
            near(named(o, "Second way: parallel coil"), 200. / 3f64.sqrt() / w, 1e-9);
        }
        assert!(up[0].note.as_ref().unwrap().contains("Across the load") && down[0].note.as_ref().unwrap().contains("Across the source"));
        assert_eq!(go("lmatch", &[1e9, 50., 10., 50., -10.])[0].value, 0.);
    }

    /// Put together again from the parts, every way gives the conjugate of the source, for loads all over the chart.
    #[test]
    fn every_match_is_one() {
        for (rs, xs) in [(50., 0.), (10., 25.), (75., -40.)] {
            for (rl, xl) in [(5., 0.), (20., -300.), (50., 60.), (75., 400.), (1000., -20.), (2., 2.)] {
                let (near, far) = if rl >= rs { ((rs, xs), (rl, xl)) } else { ((rl, xl), (rs, xs)) };
                for (b, x) in pairs(near, far).unwrap() {
                    let w = 1e9;
                    assert!(back(near, far, Part::parallel(b, w), Part::series(x, w), w) > 120., "{rs} {xs} {rl} {xl}");
                }
            }
        }
    }

    /// K(1/√2) = 1.8540746773 and K(0) = π/2: tables of elliptic integrals, such as Abramowitz and Stegun 17 (from memory,
    /// not opened). With k = 1/√2 the two integrals are equal, so on a board without end the line is 30π / √((1 + εr) / 2).
    #[test]
    fn a_coplanar_line_where_the_answer_is_known() {
        near(elliptic(0.5f64.sqrt()), 1.854_074_677_3, 1e-10);
        near(elliptic(1.), PI / 2., 1e-14);
        let gap = (2f64.sqrt() - 1.) / 2.;
        let (z, e) = coplanar(1., gap, 1e4, 9.);
        near(e, 5., 1e-6);
        near(z, 30. * PI / 5f64.sqrt(), 1e-6);
        // In air nothing slows the wave, whatever the shape.
        near(coplanar(0.35, 0.2, 0.2, 1.).1, 1., 1e-12);
        // Where the trace is far wider than the board is high, nearly all of the field is in the board.
        near(coplanar(100., 100., 1., 4.).1, 4., 0.03);
        let o = go("cpwg", &[0.35e-3, 0.2e-3, 0.2e-3, 4.3, 1e9, 360.]);
        near(o[1].value, LIGHT / 1e9 / o[2].value.sqrt(), 1e-12);
    }

    /// The sum by hand at 1 MHz of bandwidth: −173.98 + 60 + 6 + 10 = −97.98 dBm. LoRa at 125 kHz, 6 dB and −20 dB hears
    /// −137 dBm, as the data sheet of the SX1276 says (from memory, not opened).
    #[test]
    fn a_link_with_its_noise() {
        let o = go("budget", &[2.4e9, 1e3, 20., 0., 0., 6., 1e6, 10.]);
        assert!((named(&o, "Sensitivity") + 97.975).abs() < 0.005, "{o:?}");
        assert!((named(&o, "Lost on the way") - 100.05).abs() < 0.01);
        assert!((named(&o, "To spare") - (20. - 100.05 + 97.975)).abs() < 0.01);
        assert!((named(&go("budget", &[868e6, 1e3, 14., 0., 0., 6., 125e3, -20.]), "Sensitivity") + 137.).abs() < 0.1);
        assert!(Calc::find("budget").unwrap().run(&[2.4e9, 1e3, 20., 0., -3., 6., 1e6, 10.]).is_err());
    }
}
