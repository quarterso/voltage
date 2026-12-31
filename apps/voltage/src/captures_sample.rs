//! Four captures for somebody who has none at hand: a 3.3 V rail that comes up, and the reset line after it. Nobody measured
//! them. They are worked out here, and each file says so in its first line.

use std::fmt::Write;
use std::path::{Path, PathBuf};

pub const FOLDER: &str = "power-up-captures";

const LIMITS: &str = "# Power-up of four boards, made-up captures\nCH1 max <= 3.6 V\nCH1 high level 3.1..3.5 V\nCH2 rise time <= 100 us\n";

/// One step of the converter at 1 V in a division.
const STEP: f64 = 0.04;

/// The capture of one board, 1 to 4. The regulator of board 3 overshoots.
pub fn capture(board: u32) -> String {
    let mut dice = 0x9e37_79b9_u32.wrapping_mul(board);
    let mut written = |v: f64| {
        dice ^= dice << 13;
        dice ^= dice >> 17;
        dice ^= dice << 5;
        // Noise of a third of a step, then the step itself.
        ((v / STEP + f64::from(dice) / f64::from(u32::MAX) / 3. - 1. / 6.).round() * STEP * 100.).round() / 100.
    };
    let mut s = String::from("Made up by Quarter as an example. No scope measured this.\nTime (s),CH1 (V),CH2 (V)\n");
    for k in 0..2000 {
        let t = f64::from(k) * 5e-6 - 1e-3;
        let up = |from: f64, tau: f64| if t > from { 1. - (-(t - from) / tau).exp() } else { 0. };
        let over = if board == 3 && t > 0. { 1.9 * (-t / 6e-4).exp() * (t / 2.5e-4).sin().max(0.) } else { 0. };
        _ = writeln!(s, "{t:.6},{:.2},{:.2}", written(3.3 * up(0., 1.5e-4 + 1e-5 * f64::from(board)) + over), written(3.3 * up(5e-3, 2e-5)));
    }
    s
}

/// Writes the four and their limits into a folder of its own in `place`. A file that is there already is left as it is, and one
/// that is gone, as after a clean-up of the temporary folder, is written again.
pub fn put(place: &Path) -> Result<PathBuf, String> {
    let folder = place.join(FOLDER);
    let failed = |e: std::io::Error| format!("The example could not be written into {}: {e}", folder.display());
    if !folder.exists() {
        std::fs::create_dir(&folder).map_err(failed)?;
    }
    for n in 1..=4 {
        let file = folder.join(format!("board-{n}.csv"));
        if !file.exists() {
            std::fs::write(&file, capture(n)).map_err(failed)?;
        }
    }
    let limits = folder.join(crate::bench::LIMITS);
    if !limits.exists() {
        std::fs::write(&limits, LIMITS).map_err(failed)?;
    }
    Ok(folder)
}

/// The parts of the made-up RC step as they are written on them, and what they really were. Nobody measured any of it: it is
/// worked out here. The real resistor is 0.4 % over its 10 kΩ ± 1 % and the real capacitor 4 % over its 100 nF ± 5 %, so the
/// time constant is 4.4 % over the nominal 1 ms, which is inside the 6.05 % that the two tolerances allow together.
pub const RC_R_NOMINAL: f64 = 10e3;
pub const RC_C_NOMINAL: f64 = 100e-9;
pub const RC_R_REAL: f64 = 10.04e3;
pub const RC_C_REAL: f64 = 104e-9;
/// The answer that the capture was made from, in seconds: 1.04416 ms.
pub const RC_TAU_REAL: f64 = RC_R_REAL * RC_C_REAL;
/// The step of the generator, the step of the scope's converter (8 bits on 1 V a division) and its noise.
pub const RC_STEP_V: f64 = 5.0;
pub const RC_LSB: f64 = 8. / 256.;
pub const RC_NOISE: f64 = 0.008;

pub const RC_WORDS: &str = "A made-up capture of an RC charge: 5 V through R = 10 kOhm and C = 100 nF as the labels say, so tau is 1 ms by the labels. Nobody measured it. The parts in it are a little off their labels, as real parts are, and the scope reads in 8 bits (31 mV steps) with noise. The step is at 0 s.";

/// The capture as a scope exports it: a line of words, a header, 900 samples every 10 µs from 1 ms before the step to 8 ms after.
pub fn rc_step() -> String {
    // splitmix64 and Box and Muller: the same numbers on every machine.
    let mut state = 0x5eed_0f_u64;
    let mut normal = move || {
        let mut uniform = || {
            state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = state;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            ((z ^ (z >> 31)) >> 11) as f64 / (1u64 << 53) as f64
        };
        let (a, b) = (uniform().max(1e-300), uniform());
        (-2. * a.ln()).sqrt() * (std::f64::consts::TAU * b).cos()
    };
    let mut s = String::from("Made up by Quarter as an example. No scope measured this. A 5 V step through R = 10 kOhm and C = 100 nF as labelled. The step is at 0 s.\nTime (s),CH1 (V)\n");
    for k in 0..900i32 {
        let micros = (k - 100) * 10;
        let t = f64::from(micros) * 1e-6;
        let v = if micros < 0 { 0. } else { RC_STEP_V * (1. - (-t / RC_TAU_REAL).exp()) };
        // The scope has a hair of offset, noise of a quarter of a step, and a converter that rounds to its steps.
        let read = ((v + 0.004 + RC_NOISE * normal()) / RC_LSB).round() * RC_LSB;
        _ = writeln!(s, "{t:.6},{read:.5}");
    }
    s
}

/// The capture that goes with the worked example of the start page, "RC charge with limits": V(out) over two pulses that are
/// high for 7 ms of every 10 ms, which is the example once it is fixed. The parts are a little off their labels (1.004 kOhm and
/// 1.026 uF, a time constant of 1.030 ms) and the scope reads in 8 bits with noise. With the pulse still at 5 ms it does not
/// fit, as a real board would not.
pub fn worked_capture() -> String {
    const TAU: f64 = 1004. * 1.026e-6;
    let mut dice = 0x2545_f491_u32;
    let mut s = String::from("Made up by Quarter as an example. No scope measured this.\nTime (s),CH1 (V)\n");
    let mut v = 0.0_f64;
    // Every 10 us from 1 ms before the first edge to 20 ms after it.
    for k in -100..=2000_i32 {
        if k > 0 {
            // The level of the source over the step that ends here.
            let target = if (k - 1) % 1000 < 700 { RC_STEP_V } else { 0. };
            v = target + (v - target) * (-1e-5 / TAU).exp();
        }
        dice ^= dice << 13;
        dice ^= dice >> 17;
        dice ^= dice << 5;
        let noise = (f64::from(dice) / f64::from(u32::MAX) - 0.5) * 0.5;
        let read = (v / RC_LSB + noise).round() * RC_LSB;
        _ = writeln!(s, "{:.6},{read:.5}", f64::from(k) * 1e-5);
    }
    s
}

/// Writes the capture of the worked example into `place`, over one of an older version of Voltage.
pub fn put_worked(place: &Path) -> Result<PathBuf, String> {
    let file = place.join("example-capture.csv");
    let text = worked_capture();
    if std::fs::read_to_string(&file).ok().as_deref() != Some(text.as_str()) {
        std::fs::create_dir_all(place).and_then(|()| std::fs::write(&file, text)).map_err(|e| format!("The example could not be written into {}: {e}", place.display()))?;
    }
    Ok(file)
}

/// Writes `rc-step.csv` into `place`. One that is there already is the person's own and is left as it is.
pub fn put_rc_step(place: &Path) -> Result<PathBuf, String> {
    let file = place.join("rc-step.csv");
    if !file.exists() {
        std::fs::create_dir_all(place).and_then(|()| std::fs::write(&file, rc_step())).map_err(|e| format!("The example could not be written into {}: {e}", place.display()))?;
    }
    Ok(file)
}

/// Made up: a 12 V rail that is switched on into a load with an inrush, voltage and current. `voltage-math.txt` makes the
/// power of the two, and its energy is noted.
pub fn switch_on() -> String {
    let mut dice = 0x2545_f491_u32;
    let mut written = |v: f64, step: f64| {
        dice ^= dice << 13;
        dice ^= dice >> 17;
        dice ^= dice << 5;
        (v / step + f64::from(dice) / f64::from(u32::MAX) / 3. - 1. / 6.).round() * step
    };
    let mut s = String::from("Made up by Quarter as an example. No scope measured this.\nTime (s),CH1 (V),CH2 (A)\n");
    for k in 0..2000 {
        let t = f64::from(k) * 5e-6 - 1e-3;
        let up = |tau: f64| if t > 0. { 1. - (-t / tau).exp() } else { 0. };
        let inrush = if t > 0. { 1.2 * (-t / 6e-4).exp() * up(5e-5) } else { 0. };
        _ = writeln!(s, "{t:.6},{:.2},{:.3}", written(12. * up(1.5e-4), 0.08), written(0.3 * up(1e-4) + inrush, 0.012));
    }
    s
}

pub const SWITCH_ON: &str = "switch-on-power";

/// Writes the capture, its math and its limits into a folder of its own in `place`. A file that is there already is left.
pub fn put_switch_on(place: &Path) -> Result<PathBuf, String> {
    let folder = place.join(SWITCH_ON);
    let failed = |e: std::io::Error| format!("The example could not be written into {}: {e}", folder.display());
    std::fs::create_dir_all(&folder).map_err(failed)?;
    let files = [
        ("switch-on.csv", switch_on()),
        (crate::bench::math::MATH, "# The power that the rail takes in.\nP = CH1 * CH2\n".to_string()),
        (crate::bench::LIMITS, "# Made-up switch-on of a 12 V rail\nCH1 max <= 13 V\nP max <= 10 W\n".to_string()),
    ];
    for (name, text) in files {
        let at = folder.join(name);
        if !at.exists() {
            std::fs::write(&at, text).map_err(failed)?;
        }
    }
    Ok(folder)
}
