//! Around a supply: how low the impedance of a rail has to be and how many capacitors that takes, a mains supply from
//! transformer to bulk capacitor, and the peak current of an inductor against the current where it saturates.

use super::{Calc, Out, PI, above, f, held, main, note, only, out, pick, short, within, z};

pub const RAIL: Calc = Calc {
    id: "rail-impedance",
    title: "Decoupling of a power rail",
    group: "Power",
    also: "target impedance pdn decoupling capacitor bypass esr esl number of capacitors",
    fields: &[f("Rail", "V", 1.8), f("Ripple allowed", "%", 5.), f("Current steps by", "A", 1.), f("From", "Hz", 100e3), f("Up to", "Hz", 20e6), f("One capacitor", "F", 10e-6), z("Its resistance (ESR)", "Ω", 5e-3), z("Its inductance (ESL)", "H", 1e-9)],
    how: "Z = V · ripple / ΔI,  each capacitor: √(ESR² + (2πf · ESL − 1/(2πf · C))²)",
    work: rail,
};

fn rail(v: &[f64]) -> Result<Vec<Out>, String> {
    let [volts, ripple, step, from, to, cap, esr, esl] = [v[0], v[1] / 100., v[2], v[3], v[4], v[5], v[6], v[7]];
    if to < from {
        return Err("The band ends below where it begins".into());
    }
    if ripple >= 1. {
        return Err("The ripple is a part of the rail, below 100 %".into());
    }
    let want = volts * ripple / step;
    let one = |hz: f64| esr.hypot(2. * PI * hz * esl - 1. / (2. * PI * hz * cap));
    // Its impedance falls to where it rings and rises after it, so over a band it is highest at one of the two ends.
    let (low, high) = (one(from), one(to));
    let n = (low.max(high) / want * (1. - 1e-12)).ceil().max(1.);
    let mut o = vec![
        note(main("The rail may have at most", want, "Ω"), "From the regulator to the chip, over the whole band"),
        note(main("Capacitors", n, ""), if low > high { format!("The low end decides, at {}: larger capacitors help", short(from, "Hz")) } else { format!("The high end decides, at {}: less inductance helps, by smaller cases and vias close by", short(to, "Hz")) }),
        out("All of them at the low end", low / n, "Ω"),
        out("All of them at the high end", high / n, "Ω"),
    ];
    if esl > 0. {
        o.push(out("Each rings at", 1. / (2. * PI * (esl * cap).sqrt()), "Hz"));
    }
    o.push(note(out("Capacitance in all", n * cap, "F"), "As it is at this voltage: a ceramic one can lose more than half. Two different values side by side can ring against each other, and that is not in these numbers"));
    Ok(o)
}

/// The lowest voltage at a bulk capacitor behind a rectifier, under a load that draws the same current all the time. `peak`
/// is the peak of the winding. None when the capacitor runs empty between two peaks.
pub fn valley(peak: f64, drop: f64, amps: f64, cap: f64, hz: f64, both_halves: bool) -> Option<f64> {
    let w = 2. * PI * hz;
    let falls = amps / cap;
    // The diodes let go where the sine falls faster than the load empties the capacitor.
    let sine = falls / (w * peak);
    if sine >= 1. {
        return None;
    }
    let begin = sine.asin() / w;
    let start = peak * (w * begin).cos() - drop;
    let next = if both_halves { 0.5 / hz } else { 1. / hz };
    let load = |t: f64| start - falls * (t - begin);
    let wave = |t: f64| peak * (w * (t - next)).cos() - drop;
    let (mut a, mut b) = (next - 0.25 / hz, next);
    if load(a) <= wave(a) || load(b) >= wave(b) {
        return None;
    }
    for _ in 0..60 {
        let m = (a + b) / 2.;
        if load(m) > wave(m) { a = m } else { b = m }
    }
    let v = load(b);
    (v > 0.).then_some(v)
}

/// What electrolytic capacitors are usually sold for, in volts.
const RATED: [f64; 12] = [6.3, 10., 16., 25., 35., 50., 63., 80., 100., 160., 250., 450.];

pub const MAINS: Calc = Calc {
    id: "mains-supply",
    title: "Supply from the mains",
    group: "Power",
    also: "transformer rectifier bridge diode bulk capacitor ripple linear 50 hz 60 hz",
    fields: &[
        pick("Rectifier", &["Bridge", "Two diodes, middle tap", "One diode"]),
        f("Winding, effective", "V", 12.),
        f("Load", "A", 1.),
        f("Mains", "Hz", 50.),
        f("One diode drops", "V", 0.9),
        f("Ripple allowed, peak to peak", "V", 2.),
        z("Mains may be off by", "%", 10.),
        f("The regulator needs at least", "V", 7.),
        z("Capacitor may be less by", "%", 20.),
        z("Voltage without a load is higher by", "%", 20.),
    ],
    how: "C = I / (f · ΔV) / (1 − tolerance), f twice the mains for both halves,  Vpeak = √2 · Vrms − drops",
    work: mains,
};

fn mains(v: &[f64]) -> Result<Vec<Out>, String> {
    let (kind, [rms, amps, hz, diode, ripple, off, need, less, idle]) = (v[0], [v[1], v[2], v[3], v[4], v[5], v[6] / 100., v[7], v[8] / 100., v[9] / 100.]);
    if less >= 1. {
        return Err("The capacitor is less by below 100 %".into());
    }
    if off >= 1. {
        return Err("The mains is off by less than 100 %".into());
    }
    let both = kind != 3.;
    let drop = if kind == 1. { 2. * diode } else { diode };
    let peak = |k: f64| 2f64.sqrt() * rms * k;
    if ripple >= peak(1. - off) - drop {
        return Err("The ripple is as large as the voltage itself".into());
    }
    let often = if both { 2. * hz } else { hz };
    let least = amps / (often * ripple) / (1. - less);
    let cap = above(least, 12);
    // What the printed one may really be. The voltages are those with this one.
    let real = cap * (1. - less);
    let empty = "The capacitor runs empty between two peaks. Allow less ripple";
    let mid = valley(peak(1.), drop, amps, real, hz, both).ok_or(empty)?;
    let low = valley(peak(1. - off), drop, amps, real, hz, both).ok_or(empty)?;
    let top = peak(1. + off) * (1. + idle);
    // Hammond, "Transformer selection guide": direct current for each ampere of the winding, with a capacitor at the input.
    let part = [0.62, 1.0, 0.28][kind as usize - 1];
    let winding = amps / part;
    Ok(vec![
        note(main("Bulk capacitor", cap, "F"), format!("At least {}, and the next one that is made (E12). What it may be less by is in it", short(least, "F"))),
        held(main("Lowest voltage, with low mains", low, "V"), within(need, low), if within(need, low) { format!("{} above what the regulator needs", short((low - need).max(0.), "V")) } else { format!("{} below what the regulator needs. A higher winding or a larger capacitor", short(need - low, "V")) }),
        out("Peak at the capacitor", peak(1.) - drop, "V"),
        note(out("Ripple with this capacitor", peak(1.) - drop - mid, "V"), "From peak to peak. It is less than I / (f · C), since the next half comes before the time is over"),
        note(out("Highest voltage, with high mains", top, "V"), "Without a load, and with no diode drop. The capacitor and the regulator have to stand all of it"),
        note(out("Capacitor rated for", RATED.into_iter().find(|r| within(top, *r)).unwrap_or(top), "V"), if top > RATED[RATED.len() - 1] { "More than the usual ratings go to: this is the voltage itself" } else { "The next usual rating above the highest voltage" }),
        note(out("Each diode has to stand", if kind == 1. { top } else { 2. * top }, "V"), "Backwards. Take twice as much for the spikes of the mains"),
        note(out("Winding is loaded with, effective", winding, "A"), "By Hammond's selection guide: the current comes in short pulses, so it heats like a larger one"),
        out("Transformer, at least", winding * rms * if kind == 2. { 2. } else { 1. }, "VA"),
    ])
}

pub const INDUCTOR: Calc = Calc {
    id: "inductor-peak",
    title: "Peak current of an inductor",
    group: "Power",
    also: "saturation isat ripple coil buck boost converter margin",
    fields: &[
        pick("Converter", &["Buck", "Boost"]),
        f("Input", "V", 12.),
        f("Output", "V", 3.3),
        f("Output current", "A", 2.),
        f("Frequency, the lowest", "Hz", 450e3),
        f("Inductor", "H", 6.8e-6),
        z("Inductor may be less by", "%", 20.),
        only(f("Efficiency", "%", 90.), 0, 2),
        f("Saturates at", "A", 3.8),
        z("Margin you want", "%", 20.),
    ],
    how: "peak = I + ΔI / 2,  buck: ΔI = (Vin − Vout) · D / (f · L),  boost: ΔI = Vin · D / (f · L)",
    work: inductor,
};

fn inductor(v: &[f64]) -> Result<Vec<Out>, String> {
    let (buck, [vin, vout, load, hz, l, less, good, sat, want]) = (v[0] == 1., [v[1], v[2], v[3], v[4], v[5], v[6] / 100., v[7] / 100., v[8], v[9]]);
    if less >= 1. {
        return Err("The inductor is less by below 100 %".into());
    }
    if buck && vout >= vin {
        return Err("A buck converter only makes a voltage smaller".into());
    }
    if !buck && vout <= vin {
        return Err("A boost converter only makes a voltage larger".into());
    }
    if !buck && good > 1. {
        return Err("The efficiency is at most 100 %".into());
    }
    let real = l * (1. - less);
    let (duty, mean, swing) = if buck {
        let d = vout / vin;
        (d, load, (vin - vout) * d / (hz * real))
    } else {
        let d = 1. - vin * good / vout;
        (d, vout * load / (vin * good), vin * d / (hz * real))
    };
    let peak = mean + swing / 2.;
    let spare = (sat / peak - 1.) * 100.;
    let holds = within(peak * (1. + want / 100.), sat);
    let o = main("Highest inductor current", peak, "A");
    Ok(vec![
        held(o, holds, match (holds, spare >= 0.) {
            (true, _) => format!("It saturates {} above that, {}", short(spare, "%"), short(sat - peak, "A")),
            (false, true) => format!("It saturates only {} above that, and you want {}. Take one for {}", short(spare, "%"), short(want, "%"), short(peak * (1. + want / 100.), "A")),
            (false, false) => format!("It saturates {} below that. Take one for {}", short(peak - sat, "A"), short(peak * (1. + want / 100.), "A")),
        }),
        out("Room to the saturation", spare, "%"),
        note(out("Current swings by", swing, "A"), if swing / 2. > mean { "It comes down to nothing in each cycle. With a diode the real peak is then lower than this" } else { "With the least inductance and the lowest frequency" }),
        out("Mean current of the inductor", mean, "A"),
        note(out("Effective current", (mean * mean + swing * swing / 12.).sqrt(), "A"), "For its heat: compare it with the other current in the data sheet"),
        note(out("Switch is on", duty * 100., "%"), if buck { "The highest input gives the highest peak, so write that one" } else { "The lowest input gives the highest mean current, so write that one" }),
    ])
}
