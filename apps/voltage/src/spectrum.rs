//! The spectrum of a waveform, from a simulation or a capture: the FFT view of LTspice. The samples of the time span are
//! put on equal steps (a straight line between two samples), the mean is taken off and given as DC, and a Hann window is
//! laid over them. A line of the spectrum is in RMS. A tone is read from the five bins around it, so that one between two
//! bins is not read low.

use std::f64::consts::PI;

/// The most points that are transformed.
const MOST: usize = 1 << 20;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Peak {
    pub hz: f64,
    pub rms: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Spectrum {
    /// The bins above 0 Hz.
    pub hz: Vec<f64>,
    /// Each bin in dB over 1 RMS of the unit of the waveform: dBV for volts.
    pub db: Vec<f64>,
    pub from: f64,
    pub to: f64,
    pub dc: f64,
    /// The distance of two bins: 1 over the time span.
    pub bin: f64,
    /// The strongest tones first.
    pub peaks: Vec<Peak>,
    /// The harmonics 2 to 10 of the strongest tone over that tone, in percent. Or why it is not given.
    pub thd: Result<f64, String>,
    pub note: String,
}

fn fft(re: &mut [f64], im: &mut [f64]) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let (ws, wc) = (-2. * PI / len as f64).sin_cos();
        for start in (0..n).step_by(len) {
            let (mut cr, mut ci) = (1f64, 0f64);
            for k in 0..len / 2 {
                let (a, b) = (start + k, start + k + len / 2);
                let (tr, ti) = (re[b] * cr - im[b] * ci, re[b] * ci + im[b] * cr);
                re[b] = re[a] - tr;
                im[b] = im[a] - ti;
                re[a] += tr;
                im[a] += ti;
                let next = cr * wc - ci * ws;
                ci = cr * ws + ci * wc;
                cr = next;
            }
        }
        len <<= 1;
    }
}

/// The spectrum of `y` over `t` between `from` and `to`. `t` goes forward.
pub fn of(t: &[f64], y: &[f64], from: f64, to: f64) -> Result<Spectrum, String> {
    let inside: Vec<(f64, f64)> = t.iter().copied().zip(y.iter().copied()).filter(|p| p.0 >= from && p.0 <= to).collect();
    if inside.iter().any(|p| !p.1.is_finite()) {
        return Err("a sample in this time has no number".into());
    }
    let count = inside.len();
    if count < 16 {
        return Err("fewer than 16 samples in this time".into());
    }
    if inside.windows(2).any(|w| w[1].0 < w[0].0) {
        return Err("the time does not go forward".into());
    }
    let (start, end) = (inside[0].0, inside[count - 1].0);
    // The last sample begins the next period, so it is not taken twice.
    let span = end - start;
    if !(span > 0.) {
        return Err("the samples are all at one time".into());
    }
    let n = count.max(1024).next_power_of_two().min(MOST);
    let step = span / n as f64;
    let (mut re, mut at) = (Vec::with_capacity(n), 0);
    for i in 0..n {
        let now = start + i as f64 * step;
        while at + 2 < count && inside[at + 1].0 <= now {
            at += 1;
        }
        let (a, b) = (inside[at], inside[at + 1]);
        let part = if b.0 > a.0 { ((now - a.0) / (b.0 - a.0)).clamp(0., 1.) } else { 1. };
        re.push(a.1 + (b.1 - a.1) * part);
    }
    let dc = re.iter().sum::<f64>() / n as f64;
    for (i, v) in re.iter_mut().enumerate() {
        *v = (*v - dc) * (0.5 - 0.5 * (2. * PI * i as f64 / n as f64).cos());
    }
    let mut im = vec![0.; n];
    fft(&mut re, &mut im);
    // The peak value of a tone in each bin: the window halves it, and it stands on both sides of 0 Hz.
    let amp: Vec<f64> = re.iter().zip(&im).take(n / 2).map(|(r, i)| 4. * r.hypot(*i) / n as f64).collect();
    // No bin past what the samples can show.
    let last = (count / 2).max(16).min(n / 2 - 1);
    let bin = 1. / span;
    let hz: Vec<f64> = (1..=last).map(|k| k as f64 * bin).collect();
    let db: Vec<f64> = (1..=last).map(|k| 20. * (amp[k] / 2f64.sqrt()).max(1e-12).log10()).collect();
    // A tone is in the bins around its own: with a Hann window their squares are 1.5 times its own square.
    let tone = |k: usize| (amp[k.saturating_sub(2).max(1)..=(k + 2).min(last)].iter().map(|a| a * a).sum::<f64>() / 1.5 / 2.).sqrt();
    let most = amp[1..=last].iter().copied().fold(0f64, f64::max);
    let mut tops: Vec<usize> = (1..last).filter(|&k| amp[k] > most * 1e-3 && amp[k] >= amp[k - 1] && amp[k] > amp[k + 1]).collect();
    tops.sort_by(|a, b| amp[*b].total_cmp(&amp[*a]));
    let mut kept: Vec<usize> = vec![];
    for k in tops {
        if kept.len() < 8 && kept.iter().all(|o| o.abs_diff(k) > 4) {
            kept.push(k);
        }
    }
    let peaks: Vec<Peak> = kept.iter().map(|&k| {
        let (l, c, r) = (amp[k - 1].max(1e-30).ln(), amp[k].max(1e-30).ln(), amp[k + 1].max(1e-30).ln());
        let bend = l - 2. * c + r;
        let off = if bend < 0. { (0.5 * (l - r) / bend).clamp(-0.5, 0.5) } else { 0. };
        Peak { hz: (k as f64 + off) * bin, rms: tone(k) }
    }).collect();
    let thd = match peaks.first() {
        None => Err("there is no tone".to_string()),
        Some(p) if p.hz * span < 5. => Err("fewer than 5 periods of the strongest tone are in this time".to_string()),
        Some(p) => {
            let of_h: Vec<f64> = (2..=10).map(|h| (h as f64 * p.hz * span).round() as usize).take_while(|k| k + 2 <= last).map(tone).collect();
            if of_h.is_empty() {
                Err("the samples are too far apart to show a harmonic".to_string())
            } else {
                Ok(100. * of_h.iter().map(|a| a * a).sum::<f64>().sqrt() / p.rms)
            }
        }
    };
    let note = if count > MOST { format!("{count} samples, more than {MOST}: what is above {} may be false", quarter_report::text(MOST as f64 / 2. * bin, "Hz")) } else { String::new() };
    Ok(Spectrum { hz, db, from: start, to: end, dc, bin, peaks, thd, note })
}

impl Spectrum {
    /// What a person reads beside the curve: a name and a value on each row. `unit` is that of the waveform.
    pub fn rows(&self, unit: &str) -> Vec<(String, String)> {
        let mut out = vec![("From".to_string(), quarter_report::text(self.from, "s")), ("To".into(), quarter_report::text(self.to, "s")), ("Resolution".into(), quarter_report::text(self.bin, "Hz")), ("DC".into(), quarter_report::text(self.dc, unit))];
        out.extend(self.peaks.iter().map(|p| (quarter_report::text(p.hz, "Hz"), format!("{} RMS", quarter_report::text(p.rms, unit)))));
        out.push(("THD".into(), match &self.thd { Ok(v) => quarter_report::text(*v, "%"), Err(why) => format!("Not checked: {why}") }));
        if !self.note.is_empty() {
            out.push(("Note".into(), self.note.clone()));
        }
        out
    }
}
