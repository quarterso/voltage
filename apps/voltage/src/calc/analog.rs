//! Around an op amp and a converter: speed and swing of a stage, its errors, its noise, what an ADC is good for and how fast
//! it can be driven, and picking a resistor.

use super::{Calc, Out, PI, f, held, main, nearest, note, only, out, pick, series, short, tidy, within, z};

/// Boltzmann's constant, exact since 2019.
pub const BOLTZMANN: f64 = 1.380_649e-23;
/// From -3 dB of one pole to the band of white noise that it lets through.
pub const NOISE_BAND: f64 = PI / 2.;

pub const RESISTOR: Calc = Calc {
    id: "resistor",
    title: "Pick a resistor",
    group: "Every day",
    also: "nearest standard value e12 e24 e96 series iec 60063 preferred",
    fields: &[f("Value you want", "Ω", 4321.)],
    how: "IEC 60063: E96 = 10^(n/96), rounded to three digits. E24 and E12 are lists",
    work: resistor,
};

fn resistor(v: &[f64]) -> Result<Vec<Out>, String> {
    let of = |n: usize| {
        let r = nearest(v[0], n);
        (r, format!("{:+.2} % from what you want", (r / v[0] - 1.) * 100.))
    };
    let ((a, sa), (b, sb), (c, sc)) = (of(96), of(24), of(12));
    Ok(vec![note(main("Nearest of E96, 1 %", a, "Ω"), sa), note(main("Nearest of E24, 5 %", b, "Ω"), sb), note(main("Nearest of E12, 10 %", c, "Ω"), sc)])
}

pub const DIVIDER: Calc = Calc {
    id: "divider-worst",
    title: "Voltage divider, worst case",
    group: "Every day",
    also: "resistor tolerance feedback error",
    fields: &[f("Input", "V", 12.), f("Upper resistor", "Ω", 26.7e3), f("Lower resistor", "Ω", 10e3), f("Tolerance of the resistors", "%", 1.), f("Output may be off by", "%", 2.)],
    how: "Vout = Vin · R2 / (R1 + R2), with one resistor high and the other low",
    work: divider,
};

fn divider(v: &[f64]) -> Result<Vec<Out>, String> {
    let [vin, r1, r2, tol, most] = [v[0], v[1], v[2], v[3] / 100., v[4]];
    if tol >= 1. {
        return Err("A tolerance is below 100 %".into());
    }
    let at = |a: f64, b: f64| vin * r2 * b / (r1 * a + r2 * b);
    let (mid, low, high) = (at(1., 1.), at(1. + tol, 1. - tol), at(1. - tol, 1. + tol));
    let off = ((high / mid - 1.).max(1. - low / mid)) * 100.;
    Ok(vec![
        main("Output", mid, "V"),
        main("At the least", low, "V"),
        main("At the most", high, "V"),
        held(out("Farthest off", off, "%"), within(off, most), if within(off, most) { format!("{:.3} % to spare", (most - off).max(0.)) } else { format!("{:.3} % too much. Better resistors, or a smaller ratio", off - most) }),
        note(out("Current through it", vin / (r1 + r2), "A"), "The input counts as exact, and nothing is connected to the output"),
    ])
}

pub const STAGE: Calc = Calc {
    id: "op-amp-stage",
    title: "Op amp stage: speed and swing",
    group: "Signals",
    also: "closed loop bandwidth slew rate headroom single supply output offset amplifier",
    fields: &[
        pick("Connected", &["Not inverting", "Inverting"]),
        f("Gain", "", 10.),
        f("Gain-bandwidth", "Hz", 1e6),
        f("Slew rate", "V/µs", 0.5),
        f("Supply", "V", 5.),
        z("Output rests at", "V", 2.5),
        z("Output stays above ground by", "V", 0.05),
        z("Output stays below the supply by", "V", 0.05),
        f("Largest signal at the input, peak", "V", 0.1),
        f("Highest frequency of the signal", "Hz", 10e3),
        z("Offset voltage", "V", 2e-3),
    ],
    how: "band = GBW / noise gain,  slew = 2π · f · Vpeak,  offset · noise gain",
    work: stage,
};

fn stage(v: &[f64]) -> Result<Vec<Out>, String> {
    let [gain, gbw, slew, supply, rest, down, up, peak, hz, offset] = [v[1], v[2], v[3], v[4], v[5], v[6], v[7], v[8], v[9], v[10]];
    let inverting = v[0] == 2.;
    if !inverting && gain < 1. {
        return Err("A stage that does not invert has a gain of 1 or more".into());
    }
    if down + up >= supply {
        return Err("The output has no room left between its limits".into());
    }
    let noise = if inverting { 1. + gain } else { gain };
    let band = gbw / noise;
    let swing = gain * peak;
    let off = noise * offset;
    let room = (rest - swing - off - down).min(supply - up - (rest + swing + off));
    let fits = within(down + swing + off, rest) && within(rest + swing + off + up, supply);
    let room = if fits { room.max(0.) } else { room };
    let low = rest - swing - off - down < supply - up - (rest + swing + off);
    let need = 2. * PI * hz * swing * 1e-6;
    let lost = (1. - 1. / (1. + (hz / band).powi(2)).sqrt()) * 100.;
    Ok(vec![
        held(main("Works up to", band, "Hz"), within(hz, band), if within(hz, band) { format!("At your highest frequency the gain is {} less", short(lost, "%")) } else { format!("Your signal goes to {}, where {} of the gain is gone", short(hz, "Hz"), short(lost, "%")) }),
        held(main("Room left for the swing", room, "V"), fits, match (fits, low) {
            (true, true) => "The lower limit is the nearer one",
            (true, false) => "The upper limit is the nearer one",
            (false, true) => "The bottom of the signal is cut off by this much. Less gain, or let the output rest higher",
            (false, false) => "The top of the signal is cut off by this much. Less gain, or let the output rest lower",
        }),
        held(main("Slew rate it needs", need, "V/µs"), within(need, slew), if within(need, slew) { format!("{} of what the op amp has", short(need / slew * 100., "%")) } else { format!("{:.2} times what the op amp has: a sine becomes a triangle", need / slew) }),
        note(main("Offset at the output", off, "V"), if inverting { "By the noise gain, which is one more than the gain" } else { "At 25 °C, without drift and bias current" }),
        out("Whole swing up to", slew * 1e6 / (2. * PI * swing), "Hz"),
        note(out("Rises in", 0.35 / band, "s"), "From 10 % to 90 %, for a small step"),
    ])
}

/// The whole stage: from the gain that is wanted to resistors that can be bought, and then the checks of [`STAGE`] at the gain
/// that these resistors really give, at its largest over their tolerance.
pub const GAIN_STAGE: Calc = Calc {
    id: "gain-stage",
    title: "Op amp gain stage, with its resistors",
    group: "Signals",
    also: "op amp opamp amplifier inverting non inverting feedback resistor gain bandwidth slew headroom offset single supply design",
    fields: &[
        pick("Connected", &["Not inverting", "Inverting"]),
        f("Gain", "", 10.),
        f("Resistor to ground, or at the input when inverting", "Ω", 10e3),
        z("Tolerance of the resistors", "%", 1.),
        f("Gain-bandwidth", "Hz", 1e6),
        f("Slew rate", "V/µs", 0.5),
        f("Supply", "V", 5.),
        z("Output rests at", "V", 2.5),
        z("Output stays above ground by", "V", 0.05),
        z("Output stays below the supply by", "V", 0.05),
        f("Largest signal at the input, peak", "V", 0.1),
        f("Highest frequency of the signal", "Hz", 10e3),
        z("Offset voltage", "V", 2e-3),
    ],
    how: "not inverting: G = 1 + Rf / Rg,  inverting: G = Rf / Rin,  then band = GBW / (1 + Rf / Rg), slew = 2π · f · Vpeak, offset · (1 + Rf / Rg)",
    work: gain_stage,
};

fn gain_stage(v: &[f64]) -> Result<Vec<Out>, String> {
    let (inverting, [want, rg, tol]) = (v[0] == 2., [v[1], v[2], v[3] / 100.]);
    if !inverting && want < 1. {
        return Err("A stage that does not invert has a gain of 1 or more".into());
    }
    if tol >= 1. {
        return Err("A tolerance is below 100 %".into());
    }
    let ideal = if inverting { rg * want } else { rg * (want - 1.) };
    // A follower: the output goes straight to the minus input.
    let rf = if ideal < 1e-6 * rg { 0. } else { nearest(ideal, 96) };
    let gain = |k: f64| if inverting { rf / rg * k } else { 1. + rf / rg * k };
    let (got, low, high) = (gain(1.), gain((1. - tol) / (1. + tol)), gain((1. + tol) / (1. - tol)));
    let mut o = vec![
        note(main("Feedback resistor", rf, "Ω"), if rf == 0. { "A wire from the output to the minus input, and no resistor to ground".into() } else { format!("From the output to the minus input. Worked out {}, and this is the nearest of E96", short(ideal, "Ω")) }),
        note(main("Gain with it", got, ""), format!("{:+.2} % from what you want{}", (got / want - 1.) * 100., if inverting { ", and upside down" } else { "" })),
        out("Gain at the least", low, ""),
        note(out("Gain at the most", high, ""), "Over the tolerance of the resistors. The checks below are made with this one"),
    ];
    o.extend(stage(&[&[v[0], high][..], &v[4..]].concat())?);
    Ok(o)
}

/// The angles of a loop of an op amp: how many degrees are left where the loop gain is 1, and at which frequency that is.
/// The op amp falls by its gain-bandwidth, with a second pole at `second`. The network divides by `rg` (none for a current at
/// the input) with `cin` at the minus input, and `cf` lies over the feedback resistor.
pub fn feedback_margin(rf: f64, rg: Option<f64>, cin: f64, cf: f64, gbw: f64, second: Option<f64>) -> (f64, f64) {
    let share = rg.map_or(1., |g| g / (g + rf));
    let side = rg.map_or(rf, |g| rf * g / (rf + g));
    let (zero, pole) = (2. * PI * rf * cf, 2. * PI * side * (cin + cf));
    let lag = |f: f64| second.map_or(0., |s| f / s);
    let loop_gain = |f: f64| gbw / f / 1f64.hypot(lag(f)) * share * 1f64.hypot(f * zero) / 1f64.hypot(f * pole);
    let (mut a, mut b) = (gbw * share * 1e-9, gbw * 10.);
    for _ in 0..200 {
        let m = (a * b).sqrt();
        if loop_gain(m) > 1. { a = m } else { b = m }
    }
    let f = (a * b).sqrt();
    (90. - lag(f).atan().to_degrees() + (f * zero).atan().to_degrees() - (f * pole).atan().to_degrees(), f)
}

pub const FEEDBACK_CAPACITOR: Calc = Calc {
    id: "feedback-capacitor",
    title: "Capacitor that calms an op amp",
    group: "Signals",
    also: "loop compensation amplifier stability phase margin ringing oscillates feedback capacitor input capacitance transimpedance photodiode",
    fields: &[
        pick("Circuit", &["Gain by two resistors", "Current to voltage"]),
        f("Feedback resistor", "Ω", 100e3),
        only(f("Resistor from the minus input to ground or to the signal", "Ω", 10e3), 0, 1),
        f("Capacitance at the minus input", "F", 20e-12),
        f("Gain-bandwidth", "Hz", 10e6),
        f("Phase margin of the op amp at a gain of 1", "°", 60.),
        f("Phase margin you want", "°", 60.),
        z("Capacitor may be off by", "%", 5.),
    ],
    how: "loop = GBW / (j·f · (1 + j·f/f2)) · β,  β = share · (1 + j·f · 2π·Rf·Cf) / (1 + j·f · 2π·(Rf ∥ Rg)·(Cin + Cf)),  margin = 180° + its angle where it is 1",
    work: feedback_capacitor,
};

fn feedback_capacitor(v: &[f64]) -> Result<Vec<Out>, String> {
    let (two, [rf, rg, cin, gbw, own, want, off]) = (v[0] == 1., [v[1], v[2], v[3], v[4], v[5], v[6], v[7] / 100.]);
    if own > 90. {
        return Err("The phase margin of the op amp goes to 90° here".into());
    }
    if off >= 1. {
        return Err("A tolerance is below 100 %".into());
    }
    let rg = two.then_some(rg);
    // The second pole that leaves the margin `own` at a gain of 1: the loop is 1 at GBW · sin(own), and there the pole takes
    // the other 90° − own.
    let second = (own < 90. - 1e-9).then(|| gbw * own.to_radians().sin() * own.to_radians().tan());
    let of = |cf: f64| feedback_margin(rf, rg, cin, cf, gbw, second);
    let worst = |cf: f64| of(cf * (1. - off)).0.min(of(cf * (1. + off)).0);
    let bare = of(0.);
    let mut o = vec![];
    // The smallest one that does it takes the least of the band.
    let all = (-13..-6).flat_map(|d| series(12).into_iter().map(move |s| tidy(s * 10f64.powi(d))));
    let cf = if within(want, bare.0) { Some(0.) } else { all.into_iter().find(|c| within(want, worst(*c))) };
    match cf {
        Some(c) => {
            let (now, at) = (worst(c), of(c).1);
            o.push(note(main("Capacitor over the feedback resistor", c, "F"), if c == 0. { "None is needed" } else { "The smallest of E12 that does it, from 0.1 pF. The pads and the resistor alone have some 0.1 pF" }));
            o.push(held(main("Phase margin with it", now, "°"), true, "At the worse end of the capacitor. A load of capacitance at the output is not in it, and takes some of it away"));
            o.push(out("The loop ends at", at, "Hz"));
            if c > 0. {
                o.push(note(out("The feedback resistor and it make a corner at", 1. / (2. * PI * rf * c), "Hz"), "The signal is 3 dB down there, or before it"));
            }
        }
        None => o.push(held(main("Phase margin with it", (-13..-6).flat_map(|d| series(12).into_iter().map(move |s| s * 10f64.powi(d))).map(worst).fold(bare.0, f64::max), "°"), false, "The most that any capacitor up to 1 µF gives. Take smaller resistors, or an op amp with more phase margin")),
    }
    o.push(note(out("Phase margin without it", bare.0, "°"), if bare.0 < 45. { "It rings, or it may oscillate" } else { "" }));
    Ok(o)
}

pub const ERRORS: Calc = Calc {
    id: "error-budget",
    title: "Error budget of an amplifier",
    group: "Signals",
    also: "offset drift bias current tolerance open loop gain accuracy worst case root sum square rss precision",
    fields: &[
        f("Gain", "", 5.),
        f("Full scale at the input", "V", 1.),
        z("Offset voltage", "V", 1e-3),
        z("Drift of the offset", "V/°C", 10e-6),
        z("Temperature moves by", "°C", 30.),
        z("Bias current", "A", 10e-9),
        z("Offset current", "A", 2e-9),
        z("Resistance of the source", "Ω", 500.),
        f("Resistor to ground", "Ω", 10e3),
        z("Tolerance of the resistors", "%", 0.1),
        z("Drift of the resistors", "ppm/°C", 25.),
        f("Open-loop gain, the least", "dB", 100.),
        f("May be wrong by, of full scale", "%", 1.),
    ],
    how: "not inverting: Vos + TC·ΔT + Ib·(Rs − Rp) + Ios·(Rs + Rp)/2,  gain: 2·tol·(G − 1)/G + G/Aol",
    work: errors,
};

fn errors(v: &[f64]) -> Result<Vec<Out>, String> {
    let [gain, full, vos, drift, warm, ib, ios, rs, rg, tol, ppm, aol, most] = [v[0], v[1], v[2], v[3], v[4], v[5], v[6], v[7], v[8], v[9] / 100., v[10] * 1e-6, v[11], v[12]];
    if gain < 1. {
        return Err("This stage does not invert, so its gain is 1 or more".into());
    }
    if tol + ppm * warm >= 1. {
        return Err("The resistors may not be off by 100 % and more".into());
    }
    // The two feedback resistors side by side, as the minus input sees them.
    let rp = rg * (gain - 1.) / gain;
    let share = (gain - 1.) / gain;
    let a = 10f64.powf(aol / 20.);
    // One resistor high and the other low, exactly, so that the worst case is never smaller than what can happen.
    let ratio = |t: f64| share * 2. * t / (1. - t) * full;
    let (moved, aged) = (drift * warm, ratio(tol + ppm * warm) - ratio(tol));
    let (bias, unlike) = (ib * (rs - rp).abs(), ios * (rs + rp) / 2.);
    let loop_ = full * gain / (a + gain);
    let worst = vos + moved + bias + unlike + ratio(tol) + aged + loop_;
    // Two resistors, each by itself.
    let two = |t: f64| 2f64.sqrt() * share * t * full;
    let squares = [vos, moved, bias, unlike, two(tol), two(ppm * warm), loop_].iter().map(|e| e * e).sum::<f64>().sqrt();
    let part = |e: f64| e / full * 100.;
    let row = |name, e: f64| note(out(name, e, "V"), format!("{} of full scale", if part(e) >= 0.01 || e == 0. { short(part(e), "%") } else { format!("{} ppm", short(part(e) * 1e4, "")) }));
    let of = part(worst);
    let all = [("the offset", vos), ("the drift of the offset", moved), ("the bias current", bias), ("the offset current", unlike), ("the tolerance of the resistors", ratio(tol)), ("the drift of the resistors", aged), ("the open-loop gain", loop_)];
    let top = all.iter().max_by(|a, b| a.1.total_cmp(&b.1)).map_or("", |t| t.0);
    Ok(vec![
        held(main("Worst case, of full scale", of, "%"), within(of, most), if within(of, most) { format!("{} to spare. The largest part is {top}", short((most - of).max(0.), "%")) } else { format!("{} too much. The largest part is {top}", short(of - most, "%")) }),
        note(main("Root sum square, of full scale", part(squares), "%"), "What is likely when the errors have nothing to do with each other"),
        out("Worst case at the input", worst, "V"),
        out("Worst case at the output", worst * gain, "V"),
        row("From the offset", vos),
        row("From its drift", moved),
        row("From the bias current", bias),
        row("From the offset current", unlike),
        row("From the tolerance of the resistors", ratio(tol)),
        row("From the drift of the resistors", aged),
        note(row("From the open-loop gain", loop_), "It is the same way every time, so a calibration takes it out"),
        note(out("Good for", (1. / (of / 100.)).log2().max(0.), "bits"), "At the worst case. Noise, the common mode and the supply are not in this budget"),
    ])
}

/// Volts for each square root of a hertz, of a resistor at a temperature in °C.
pub fn johnson(r: f64, celsius: f64) -> f64 {
    (4. * BOLTZMANN * (celsius + 273.15) * r).sqrt()
}

pub const RESISTOR_NOISE: Calc = Calc {
    id: "resistor-noise",
    title: "Noise of a resistor",
    group: "Signals",
    also: "thermal johnson nyquist density",
    fields: &[f("Resistor", "Ω", 1e3), f("Temperature", "°C", 25.), f("Band", "Hz", 10e3)],
    how: "e = √(4 · k · T · R · B)",
    work: resistor_noise,
};

fn resistor_noise(v: &[f64]) -> Result<Vec<Out>, String> {
    if v[1] < -273.15 {
        return Err("Nothing is colder than -273.15 °C".into());
    }
    let e = johnson(v[0], v[1]);
    let rms = e * v[2].sqrt();
    Ok(vec![main("Noise", rms, "V"), note(main("Density", e, "V/√Hz"), "The same at every frequency"), note(out("From peak to peak", rms * 6.6, "V"), "6.6 times: 999 of 1000 readings are inside"), out("As a current", e / v[0], "A/√Hz")])
}

pub const NOISE: Calc = Calc {
    id: "noise",
    title: "Noise of an op amp stage",
    group: "Signals",
    also: "signal to noise ratio snr noise figure density amplifier",
    fields: &[
        f("Gain", "", 101.),
        z("Resistance of the source", "Ω", 1e3),
        f("Resistor to ground", "Ω", 1e3),
        f("Voltage noise of the op amp", "V/√Hz", 5e-9),
        z("Current noise of the op amp", "A/√Hz", 1.6e-15),
        f("Band, to 3 dB", "Hz", 10e3),
        f("Signal at the input, effective", "V", 10e-3),
        f("Temperature", "°C", 25.),
    ],
    how: "e² = en² + in² · (Rs² + Rp²) + 4kT · (Rs + Rp),  Rp = Rg ‖ Rf,  band · π/2",
    work: noise,
};

fn noise(v: &[f64]) -> Result<Vec<Out>, String> {
    let [gain, rs, rg, en, i, hz, signal, t] = [v[0], v[1], v[2], v[3], v[4], v[5], v[6], v[7]];
    if gain < 1. {
        return Err("This stage does not invert, so its gain is 1 or more".into());
    }
    if t < -273.15 {
        return Err("Nothing is colder than -273.15 °C".into());
    }
    let rp = rg * (gain - 1.) / gain;
    let current = i * rs.hypot(rp);
    let heat = johnson(rs + rp, t);
    let all = en.hypot(current).hypot(heat);
    let band = (hz * NOISE_BAND).sqrt();
    let rms = all * band;
    let top = [("the voltage noise of the op amp", en), ("its current noise: take smaller resistors", current), ("the resistors: take smaller ones", heat)].into_iter().max_by(|a, b| a.1.total_cmp(&b.1)).map_or("", |t| t.0);
    let mut o = vec![
        note(main("Noise at the output", rms * gain, "V"), format!("Most of it is {top}")),
        main("Signal over noise", 20. * (signal / rms).log10(), "dB"),
    ];
    // Without a source resistance there is no noise to be compared with.
    if rs > 0. {
        o.push(note(main("Noise figure", 20. * (all / johnson(rs, t)).log10(), "dB"), "Over the noise that the source has by itself"));
    }
    o.extend([
        out("Noise at the input", rms, "V"),
        out("Its density", all, "V/√Hz"),
        out("Of it the voltage noise", en, "V/√Hz"),
        out("Of it the current noise", current, "V/√Hz"),
        out("Of it the resistors", heat, "V/√Hz"),
        note(out("From peak to peak at the output", rms * gain * 6.6, "V"), "The rise of the noise at low frequencies (1/f) is not in it"),
    ]);
    Ok(o)
}

pub const ADC_SYSTEM: Calc = Calc {
    id: "adc-system",
    title: "What a converter is good for",
    group: "Signals",
    also: "adc snr sinad enob jitter clock thd dynamic range effective bits",
    fields: &[f("Bits", "", 14.), f("Frequency of the signal", "Hz", 100e6), z("Jitter of the clock, effective", "s", 400e-15), z("Noise of the converter, effective", "LSB", 1.), f("Distortion (THD)", "dB", -85.), z("Signal is below full scale by", "dB", 1.)],
    how: "SNR = 6.02 · N + 1.76,  jitter: −20 · log(2π · f · tj),  ENOB = (SINAD − 1.76) / 6.02",
    work: adc_system,
};

fn adc_system(v: &[f64]) -> Result<Vec<Out>, String> {
    let [bits, hz, jitter, lsb, thd, below] = [v[0].round(), v[1], v[2], v[3], -v[4].abs(), v[5]];
    if !(1. ..=32.).contains(&bits) {
        return Err("Bits go from 1 to 32".into());
    }
    let full = 2f64.powf(bits) / 8f64.sqrt();
    // As powers of noise against the signal. The jitter grows with the signal, and the others do not.
    let step = (1. / 12f64.sqrt() / full).powi(2);
    let (own, shake) = ((lsb / full).powi(2), (2. * PI * hz * jitter).powi(2));
    let less = 10f64.powf(below / 10.);
    let (step, own) = (step * less, own * less);
    let db = |p: f64| -10. * p.log10();
    let snr = db(step + own + shake);
    let sinad = db(step + own + shake + 10f64.powf(thd / 10.));
    let whole = 6.0206 * bits + 1.7609;
    let top = [("its steps", step), ("its own noise", own), ("the jitter of the clock", shake), ("the distortion", 10f64.powf(thd / 10.))].into_iter().max_by(|a, b| a.1.total_cmp(&b.1)).map_or("", |t| t.0);
    let mut o = vec![
        note(main("Effective bits", (sinad + below - 1.7609) / 6.0206, "bits"), format!("What limits it most is {top}")),
        main("Signal over noise", snr, "dB"),
        main("Signal over noise and distortion", sinad, "dB"),
        note(out("A perfect one of these bits", whole, "dB"), "At full scale"),
    ];
    if jitter > 0. {
        o.push(out("The jitter alone allows", db(shake), "dB"));
    }
    if lsb > 0. {
        o.push(out("Its own noise alone allows", db(own), "dB"));
    }
    o.push(note(out("Jitter as large as the steps", 10f64.powf(-whole / 20.) / (2. * PI * hz), "s"), "Stay well below it to use every bit at this frequency"));
    Ok(o)
}

pub const ADC_DRIVE: Calc = Calc {
    id: "adc-drive",
    title: "Time to settle into a converter",
    group: "Signals",
    also: "adc driver acquisition sample hold source impedance rc settling",
    fields: &[f("Bits", "", 12.), f("Resistance of the source", "Ω", 1e3), z("Resistance of the switch inside", "Ω", 1e3), f("Capacitor that samples", "F", 8e-12), f("Time to sample", "s", 500e-9), f("Settles to within", "LSB", 0.5)],
    how: "t = (Rs + Rsw) · C · ln(2^N / part of a step)",
    work: adc_drive,
};

fn adc_drive(v: &[f64]) -> Result<Vec<Out>, String> {
    let [bits, rs, inside, cap, time, part] = [v[0].round(), v[1], v[2], v[3], v[4], v[5]];
    if !(1. ..=32.).contains(&bits) {
        return Err("Bits go from 1 to 32".into());
    }
    let n = 2f64.powf(bits);
    if part >= n {
        return Err("That is the whole range, so there is nothing to settle".into());
    }
    let taus = (n / part).ln();
    let tau = (rs + inside) * cap;
    let need = tau * taus;
    let most = time / (cap * taus) - inside;
    let o = held(main("Needs", need, "s"), within(need, time), if within(need, time) { format!("{} to spare", short((time - need).max(0.), "s")) } else { format!("{} too long. A smaller source resistance, an op amp before it, or a longer time to sample", short(need - time, "s")) });
    Ok(vec![
        o,
        if most > 0. { main("Largest source resistance", most, "Ω") } else { note(main("Largest source resistance", most, "Ω"), "Below nothing: the switch inside alone is too slow for this time") },
        note(out("Time constants it takes", taus, ""), "For a step over the whole range"),
        out("Time constant", tau, "s"),
        note(out("Bits it settles to in your time", ((time / tau).exp() * part).log2().clamp(0., bits), "bits"), "The op amp before it has to settle too, and that is not in this number"),
    ])
}
