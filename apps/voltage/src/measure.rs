//! What a person reads off a curve: the numbers a scope shows, and the ones a Bode plot is drawn for.

/// The numbers of one curve between two places of its axis.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Measured {
    pub min: f64,
    pub max: f64,
    pub peak_to_peak: f64,
    /// Over time, not over points: a simulator's points are not evenly spaced. Of a curve that repeats, over its whole
    /// periods, as the mean and the RMS of a cycle on a scope: a limit means the same on the bench and in a simulation.
    pub mean: f64,
    pub rms: f64,
    /// Only for what repeats: the times from rise to rise and from fall to fall, two or more of them, are nearly the same.
    /// That is so from one and a half periods on. `None` for a curve that does not repeat.
    pub frequency: Option<f64>,
    /// How many whole periods the frequency comes from.
    pub periods: usize,
    /// Where its whole periods begin, when they are not all of the curve: the mean and the RMS are from there on, and what lies
    /// before the first and after the last of them is in neither.
    pub whole_from: Option<f64>,
    /// How much of its whole periods it is above the middle.
    pub duty: Option<f64>,
    /// Where it stays when it is low, and when it is high. `None` for a half in which it stays nowhere.
    pub settled: (Option<f64>, Option<f64>),
    /// From 10 % to 90 % between the two levels where it stays, the first time. Where it stays nowhere, its lowest or
    /// highest counts. An overshoot is no level: counted as one, it makes the time too long.
    pub rise: Option<f64>,
    /// The points that lie on that edge, and the time from the one before it to the one after it. With fewer than two on
    /// the edge, a capture says only that the rise is shorter than that.
    pub edge: Option<(usize, f64)>,
    /// The samples at one end of a capture that are in neither the levels nor the periods. See [`LeftOut`].
    pub left_out: Option<LeftOut>,
}

/// A few samples at the very start or the very end of a capture, far from a curve that repeats: what a scope kept from before
/// its trigger, or a real glitch. Nobody can tell which from the file. So the levels, the frequency, the mean and the RMS are
/// of the rest, the highest and the lowest are of all samples, and what was measured with them is kept here: nothing passes
/// that would not pass with them.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct LeftOut {
    pub samples: usize,
    /// At the start of the capture, and not at its end.
    pub at_start: bool,
    /// Of the whole capture.
    pub mean: f64,
    pub rms: f64,
    /// The levels as they are found with these samples.
    pub settled: (Option<f64>, Option<f64>),
}

impl LeftOut {
    /// "first 4 samples", "last sample".
    pub fn words(&self) -> String {
        let end = if self.at_start { "first" } else { "last" };
        if self.samples == 1 { format!("{end} sample") } else { format!("{end} {} samples", self.samples) }
    }

    /// Why nothing passes that is counted on the levels and the edges of the rest of this channel.
    pub fn unknown(&self, channel: &str) -> String {
        let (are, they) = if self.samples == 1 { ("is", "it is") } else { ("are", "they are") };
        format!("The {} of {channel} {are} far from the rest of the waveform, and the file does not say whether {they} real.", self.words())
    }
}

/// Samples at an end are left out only when they are fewer than one in this many.
const FEW_OF: usize = 100;

/// And only when the rest goes this far, as a part of the way from the lowest to the highest of all. The ripple of a rail that
/// was switched on, or that dipped, is far under it: there the short stretch is the signal, and the ripple is not.
const REST_GOES: f64 = 0.25;

/// The samples of a capture without a single short stretch at its start or its end that is alone in the lower or the upper half
/// of the span. None when there is no such stretch.
fn without_an_end(y: &[f64], min: f64, max: f64) -> Option<std::ops::Range<usize>> {
    let (n, middle) = (y.len(), min + (max - min) / 2.);
    let high = y.iter().filter(|v| **v > middle).count();
    [(true, high), (false, n - high)].into_iter().filter(|(_, k)| *k > 0 && k * FEW_OF < n).find_map(|(upper, k)| {
        let there = |part: &[f64]| part.iter().all(|v| (*v > middle) == upper);
        if there(&y[..k]) { Some(k..n) } else { there(&y[n - k..]).then_some(0..n - k) }
    })
}

impl Measured {
    /// How many whole periods the mean and the RMS are of, and where they begin, when they are not all of the curve.
    pub fn over(&self) -> Option<(usize, f64)> {
        self.whole_from.map(|t| (self.periods, t))
    }

    /// What the mean and the RMS are taken over, when it is a part of the curve: "over 2 whole periods from 500 µs".
    pub fn window(&self, unit: &str) -> Option<String> {
        self.whole_from.map(|t| whole_periods(self.periods, Some((t, unit))))
    }
}

/// "over 2 whole periods from 500 µs", or without its start where the times of a file are not known.
pub fn whole_periods(n: usize, from: Option<(f64, &str)>) -> String {
    format!("over {n} whole period{}{}", if n == 1 { "" } else { "s" }, from.map_or(String::new(), |(t, unit)| format!(" from {}", quarter_report::text(t, unit))))
}

/// The whole periods of a curve: the time that they take, how many they are, and how much of it is above the middle.
/// An edge counts when it goes from under 35 % to over 65 % of the span, so noise around the middle is no period. `whole` is
/// from when to when the capture goes, which is more than `x` when an end of it is left out.
fn periods(x: &[f64], y: &[f64], base: f64, top: f64, whole: (f64, f64)) -> Option<(f64, usize, f64, f64)> {
    let at = |part: f64| base + part * (top - base);
    let (low, middle, high) = (at(0.35), at(0.5), at(0.65));
    let (mut ups, mut downs): (Vec<f64>, Vec<f64>) = (vec![], vec![]);
    // The last crossing of the middle, up and down, before the edge is complete.
    let (mut up, mut down) = (None, None);
    let mut state = None;
    for i in 0..x.len() {
        if i > 0 {
            let (a, b) = (y[i - 1] - middle, y[i] - middle);
            let cross = || x[i - 1] + (x[i] - x[i - 1]) * a / (a - b);
            if a < 0. && b >= 0. { up = Some(cross()) }
            if a >= 0. && b < 0. { down = Some(cross()) }
        }
        if y[i] > high && state != Some(true) {
            if state == Some(false) { ups.extend(up) }
            state = Some(true);
        } else if y[i] < low && state != Some(false) {
            if state == Some(true) { downs.extend(down) }
            state = Some(false);
        }
    }
    let between = |v: &[f64]| v.windows(2).map(|w| w[1] - w[0]).collect::<Vec<f64>>();
    let all: Vec<f64> = between(&ups).into_iter().chain(between(&downs)).collect();
    let mean = all.iter().sum::<f64>() / all.len().max(1) as f64;
    // The fewer there are, the closer they have to be: two that agree by chance are not rare.
    let apart = if all.len() < 5 { 0.05 } else { 0.2 };
    if all.len() < 2 || all.iter().any(|t| (t / mean - 1.).abs() > apart) {
        return None;
    }
    // The curve has to repeat over the whole capture, however many periods it has. Pulses that stop, or that begin late,
    // leave a part that no whole period holds: mean and RMS over the periods alone would leave it out.
    let ends = |f: fn(f64, f64) -> f64, v: [Option<&f64>; 2]| v.into_iter().flatten().copied().reduce(f);
    let (first, last) = (ends(f64::min, [ups.first(), downs.first()])?, ends(f64::max, [ups.last(), downs.last()])?);
    if first - whole.0 > 1.2 * mean || whole.1 - last > 1.2 * mean {
        return None;
    }
    // Whole periods from the edges of which there are more.
    let (from, to, n, rises) = if ups.len() >= downs.len() { (ups[0], ups[ups.len() - 1], ups.len() - 1, true) } else { (downs[0], downs[downs.len() - 1], downs.len() - 1, false) };
    let until = |starts: &[f64], ends: &[f64]| starts.iter().filter(|s| **s >= from && **s < to).filter_map(|s| ends.iter().find(|e| *e > s).map(|e| e - s)).sum::<f64>();
    let above = if rises { until(&ups, &downs) } else { (to - from) - until(&downs, &ups) };
    Some((to - from, n, above, from))
}

/// The mean and the RMS of a curve between two places of its axis, a straight line between two points, and the pieces at
/// both ends cut where the places are.
fn averages(x: &[f64], y: &[f64], from: f64, to: f64, sampled: bool) -> Option<(f64, f64)> {
    let (mut area, mut square) = (0., 0.);
    for k in 1..x.len() {
        let (lo, hi) = (x[k - 1].max(from), x[k].min(to));
        if hi <= lo {
            continue;
        }
        let at = |t: f64| y[k - 1] + (y[k] - y[k - 1]) * (t - x[k - 1]) / (x[k] - x[k - 1]);
        let (h, a, b) = (hi - lo, at(lo), at(hi));
        area += h * (a + b) / 2.;
        // The capture of a scope: the trapezoid on the squares of its samples. Between two samples of broadband noise nothing
        // is known, and a straight line between them would leave out a third of the power (RMS 18 % low). A calculated curve is
        // that straight line.
        square += if sampled { h * (a * a + b * b) / 2. } else { h * (a * a + a * b + b * b) / 3. };
    }
    (to > from).then(|| (area / (to - from), (square / (to - from)).sqrt()))
}

/// The level at which a curve stays in the lower and in the upper half of its span, by the time it spends there, as a
/// scope finds its base and its top.
fn settled(x: &[f64], y: &[f64], min: f64, max: f64, sampled: bool) -> (Option<f64>, Option<f64>) {
    const BINS: usize = 100;
    /// Each bin again in a hundred, to say where in it the level is.
    const FINE: usize = BINS * 100;
    let mut time = vec![0f64; FINE];
    let mut sum = vec![0f64; FINE];
    for k in 1..x.len() {
        // A step of a simulator can cross many bins, so its time is shared out among them.
        let (a, b, h) = (y[k - 1], y[k], x[k] - x[k - 1]);
        let n = if sampled { 1 } else { (((b - a).abs() / (max - min) * BINS as f64).ceil() as usize).clamp(1, BINS) };
        for i in 0..n {
            let v = if sampled { b } else { a + (b - a) * (i as f64 + 0.5) / n as f64 };
            let bin = (((v - min) / (max - min) * FINE as f64) as usize).min(FINE - 1);
            time[bin] += h / n as f64;
            sum[bin] += v * h / n as f64;
        }
    }
    let each = FINE / BINS;
    let level = |from: usize| {
        let bins: Vec<f64> = (from..from + BINS / 2).map(|b| time[b * each..(b + 1) * each].iter().sum()).collect();
        let top = (0..bins.len()).max_by(|a, b| bins[*a].total_cmp(&bins[*b]))?;
        let near = top.saturating_sub(1)..(top + 2).min(bins.len());
        let there: f64 = bins[near.clone()].iter().sum();
        // Evenly spread, three bins of fifty hold 6 % of the time. A level holds far more.
        if there <= 0.25 * bins.iter().sum::<f64>() {
            return None;
        }
        // The value in the middle of that time. A mean would count the way there as a part of the level.
        let mut gone = 0.;
        ((from + near.start) * each..(from + near.end) * each).find(|b| { gone += time[*b]; gone >= there / 2. }).map(|b| sum[b] / time[b])
    };
    (level(0), level(BINS / 2))
}

/// A level as it is shown to a person: one under a millionth of the span is the rounding of the data, and reads 0. The
/// number that was worked out stays as it is in the JSON and in the cells of the workbook.
pub fn shown_level(v: f64, min: f64, max: f64) -> f64 {
    if v.abs() < 1e-6 * (max - min) { 0. } else { v }
}

/// The size of a complex curve in decibels, point by point. What is no number, such as 0 divided by 0, stays none: it is not
/// a very small size.
pub fn decibels(re: &[f64], im: &[f64]) -> Vec<f64> {
    let one = |size: f64| if size.is_nan() { size } else { 20. * size.max(1e-30).log10() };
    re.iter().zip(im).map(|(a, b)| one(a.hypot(*b))).collect()
}

pub fn value_at(x: &[f64], y: &[f64], at: f64) -> Option<f64> {
    if x.is_empty() || at < x[0] || at > x[x.len() - 1] {
        return None;
    }
    let i = x.partition_point(|v| *v < at).clamp(1, x.len().max(2) - 1);
    if x.len() == 1 {
        return Some(y[0]);
    }
    let (a, b) = (x[i - 1], x[i]);
    Some(if a == b { y[i] } else { y[i - 1] + (y[i] - y[i - 1]) * (at - a) / (b - a) })
}

/// The places at which a curve goes up through a level, and those at which it goes down.
pub fn crossings(x: &[f64], y: &[f64], level: f64) -> (Vec<f64>, Vec<f64>) {
    let (mut up, mut down) = (vec![], vec![]);
    for i in 1..x.len() {
        let (a, b) = (y[i - 1] - level, y[i] - level);
        if a < 0. && b >= 0. {
            up.push(x[i - 1] + (x[i] - x[i - 1]) * a / (a - b));
        } else if a >= 0. && b < 0. {
            down.push(x[i - 1] + (x[i] - x[i - 1]) * a / (a - b));
        }
    }
    (up, down)
}

/// A curve that was calculated: between two points it goes in a straight line.
pub fn measure(x: &[f64], y: &[f64], from: f64, to: f64) -> Option<Measured> {
    of(x, y, from, to, false)
}

/// The lowest and the highest of every curve of a sweep of two sources (each `run` points long) between `from` and `to`,
/// and how many curves had something there. A sweep that goes down is read as well.
pub fn over_runs(x: &[f64], y: &[f64], run: usize, from: f64, to: f64) -> Option<(f64, f64, usize)> {
    let run = if run == 0 { x.len() } else { run.min(x.len()) };
    let (mut lo, mut hi, mut curves) = (f64::INFINITY, f64::NEG_INFINITY, 0);
    for (xs, ys) in x.chunks(run.max(1)).zip(y.chunks(run.max(1))) {
        let mut seen = false;
        for (_, v) in xs.iter().zip(ys).filter(|(a, v)| **a >= from && **a <= to && v.is_finite()) {
            (lo, hi, seen) = (lo.min(*v), hi.max(*v), true);
        }
        curves += usize::from(seen);
    }
    (curves > 0).then_some((lo, hi, curves))
}

/// The capture of a scope. Its levels are found in the samples alone: what lies between two codes of the converter was
/// never measured.
pub fn capture(x: &[f64], y: &[f64]) -> Option<Measured> {
    of(x, y, f64::NEG_INFINITY, f64::INFINITY, true)
}

fn of(x: &[f64], y: &[f64], from: f64, to: f64, sampled: bool) -> Option<Measured> {
    let (i, j) = (x.partition_point(|v| *v < from), x.partition_point(|v| *v <= to));
    let (x, y) = (x.get(i..j)?, y.get(i..j)?);
    if x.len() < 2 || y.iter().any(|v| !v.is_finite()) {
        return None;
    }
    let (min, max) = y.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| (a.min(*v), b.max(*v)));
    let span = x[x.len() - 1] - x[0];
    let (mut area, mut square) = (0., 0.);
    for k in 1..x.len() {
        let (h, a, b) = (x[k] - x[k - 1], y[k - 1], y[k]);
        area += h * (a + b) / 2.;
        // A calculated curve goes in a straight line between two points, and its square is exact. A capture is its samples:
        // a straight line between two samples of broadband noise would leave out a third of its power.
        square += if sampled { h * (a * a + b * b) / 2. } else { h * (a * a + a * b + b * b) / 3. };
    }
    let mut m = Measured { min, max, peak_to_peak: max - min, mean: area / span, rms: (square / span).sqrt(), ..Measured::default() };
    if max - min > 1e-9 * max.abs().max(min.abs()) && span > 0. {
        m.settled = settled(x, y, min, max, sampled);
        let (mut base, mut top) = (m.settled.0.unwrap_or(min), m.settled.1.unwrap_or(max));
        let ends = (x[0], x[x.len() - 1]);
        let mut repeats = periods(x, y, base, top, ends);
        // A run of a simulator has no samples that belong to nothing.
        if let Some(rest) = without_an_end(y, min, max).filter(|_| sampled && repeats.is_none()) {
            let (rx, ry) = (&x[rest.clone()], &y[rest.clone()]);
            let (low, high) = ry.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| (a.min(*v), b.max(*v)));
            if high > low {
                let levels = settled(rx, ry, low, high, sampled);
                let (b, t) = (levels.0.unwrap_or(low), levels.1.unwrap_or(high));
                if let Some(found) = periods(rx, ry, b, t, ends).filter(|_| t - b >= REST_GOES * (max - min)) {
                    m.left_out = Some(LeftOut { samples: y.len() - ry.len(), at_start: rest.start > 0, mean: m.mean, rms: m.rms, settled: m.settled });
                    (m.settled, base, top, repeats) = (levels, b, t, Some(found));
                }
            }
        }
        if let Some((time, n, above, start)) = repeats {
            (m.frequency, m.periods, m.duty) = (Some(n as f64 / time), n, Some(above / time));
            // A capture or a run of a repeating curve ends where it ends, mostly in the middle of a period: 2.5 periods of a
            // square wave have a mean of 40 % or 60 % of its height, not 50 %. Its mean and RMS are of its whole periods.
            if let Some(both) = averages(x, y, start, start + time, sampled) {
                (m.mean, m.rms) = both;
                // A thousandth of a period is where an edge is read, and no part that was left out.
                m.whole_from = Some(start).filter(|_| span - time > 1e-3 * time / n as f64);
            }
        }
        let low = crossings(x, y, base + 0.1 * (top - base)).0;
        let high = crossings(x, y, base + 0.9 * (top - base)).0;
        // The last time it leaves the low level before it first reaches the high one: noise can cross the low one often.
        let edge = low.first().and_then(|a| high.iter().find(|b| *b > a)).and_then(|b| low.iter().rfind(|a| *a < b).map(|a| (*a, *b)));
        m.rise = edge.map(|(a, b)| b - a);
        m.edge = edge.map(|(a, b)| {
            let (i, j) = (x.partition_point(|v| *v <= a), x.partition_point(|v| *v < b));
            (j - i, x[j.min(x.len() - 1)] - x[i.max(1) - 1])
        });
    }
    Some(m)
}

/// How many time constants of the bandwidth limit are left out at the start, while the filter settles.
pub const SETTLE: f64 = 8.;

/// RMS and peak to peak of a capture through the bandwidth limit, and how far the two ways of working the filter out are apart.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Noise {
    /// The higher of the two, for each.
    pub rms: f64,
    pub p2p: f64,
    /// How far the two ways are apart: added to the doubt of the value, so a limit between them is never called.
    pub rms_doubt: f64,
    pub p2p_doubt: f64,
    /// The whole periods that the RMS is of, and where they begin, when they are not all that was measured.
    pub over: Option<(usize, f64)>,
    /// The samples that the RMS leaves out, when there are any: see [`Measured::left_out`].
    pub left_out: Option<LeftOut>,
}

/// The most bandwidth that a capture can hold, as a part of its sample rate.
pub const MOST_OF_RATE: f64 = 0.25;

/// A capture as a scope shows it with its bandwidth limit on: through ONE POLE, a first-order low-pass whose -3 dB point is
/// `fc` hertz, RC with τ = 1 / (2π fc). It is worked out two ways, which bracket the truth for noise when the bandwidth is
/// not far under the sample rate:
///   trapezoid: y[k] = ((1 - a) y[k-1] + a (x[k] + x[k-1])) / (1 + a), a = Δt / 2τ. Reads LOW (white noise at fc = fs/10: 0.489
///     of its sigma, against 0.524 for the analog pole up to fs/2).
///   exact step: y[k] = y[k-1] + (1 - e^(-Δt/τ)) (x[k] - y[k-1]). Reads HIGH (0.552 at fc = fs/10).
/// For a sine of frequency f the trapezoid gain is 1 / sqrt(1 + (tan(π f Δt) / (π fc Δt))²), which is the analog
/// 1 / sqrt(1 + (f / fc)²) when f Δt is small. Both work for samples that are not evenly spaced.
/// The higher one is given, and the difference is its doubt. A bandwidth above a quarter of the sample rate (the largest step
/// counts) is refused: the capture has too few samples in the band. The first [`SETTLE`] time constants are left out while the
/// filter settles; a capture not at least twice as long is not measured, and the answer says so.
pub fn band_limited(x: &[f64], y: &[f64], fc: f64) -> Result<Noise, String> {
    if !(fc.is_finite() && fc > 0.) {
        return Err("The bandwidth limit is no frequency above zero.".into());
    }
    if x.len() != y.len() || x.len() < 2 || y.iter().chain(x).any(|v| !v.is_finite()) {
        return Err("The capture has no samples that a bandwidth limit can be applied to.".into());
    }
    if x.windows(2).any(|w| w[1] <= w[0]) {
        return Err("The time of the capture does not go forward, so a bandwidth limit cannot be applied.".into());
    }
    let longest = x.windows(2).map(|w| w[1] - w[0]).fold(0., f64::max);
    if fc > MOST_OF_RATE / longest {
        return Err(format!("The capture is sampled too slowly for this bandwidth: {} (a sample every {} at the most) holds at most {} of bandwidth, a quarter of the sample rate.", quarter_report::text(1. / longest, "Hz"), quarter_report::text(longest, "s"), quarter_report::text(MOST_OF_RATE / longest, "Hz")));
    }
    let tau = 1. / (2. * std::f64::consts::PI * fc);
    let (settle, span) = (SETTLE * tau, x[x.len() - 1] - x[0]);
    if span < 2. * settle {
        return Err(format!("The capture is {} long. A bandwidth limit of {} needs {} for the filter to settle and as much again to measure.", quarter_report::text(span, "s"), quarter_report::text(fc, "Hz"), quarter_report::text(settle, "s")));
    }
    let from = x.partition_point(|t| *t - x[0] < settle);
    let ways = [false, true].map(|exact| {
        let mut out = Vec::with_capacity(y.len());
        out.push(y[0]);
        for k in 1..y.len() {
            let dt = x[k] - x[k - 1];
            out.push(if exact {
                out[k - 1] + (1. - (-dt / tau).exp()) * (y[k] - out[k - 1])
            } else {
                let a = dt / (2. * tau);
                ((1. - a) * out[k - 1] + a * (y[k] + y[k - 1])) / (1. + a)
            });
        }
        capture(&x[from..], &out[from..])
    });
    let [Some(a), Some(b)] = ways else { return Err("The capture has too few samples after the filter has settled.".to_string()) };
    Ok(Noise { rms: a.rms.max(b.rms), p2p: a.peak_to_peak.max(b.peak_to_peak), rms_doubt: (a.rms - b.rms).abs(), p2p_doubt: (a.peak_to_peak - b.peak_to_peak).abs(), over: if a.rms > b.rms { a } else { b }.over(), left_out: a.left_out.or(b.left_out) })
}

/// One edge from 10 % to 90 %, or from 90 % to 10 % of a fall.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Edge {
    /// When it begins.
    pub at: f64,
    pub time: f64,
    /// The samples that lie on it, and the time from the one before it to the one after it.
    pub on: usize,
    pub under: f64,
}

/// Every complete rise of a curve between two levels, and not only the first: one that goes back before it reaches 90 % is
/// none. Each begins where the curve leaves the low level for the last time.
pub fn rises(x: &[f64], y: &[f64], base: f64, top: f64) -> Vec<Edge> {
    let (low, high) = (base + 0.1 * (top - base), base + 0.9 * (top - base));
    let (mut out, mut from) = (vec![], None);
    for i in 1..x.len() {
        let cross = |l: f64| x[i - 1] + (x[i] - x[i - 1]) * (l - y[i - 1]) / (y[i] - y[i - 1]);
        if y[i - 1] < low && y[i] >= low {
            from = Some((i, cross(low)));
        }
        if y[i - 1] < high && y[i] >= high {
            out.extend(from.take().map(|(k, a): (usize, f64)| Edge { at: a, time: cross(high) - a, on: i - k, under: x[i] - x[k - 1] }));
        }
    }
    out
}

/// Every complete fall, from 90 % to 10 %: the rises of the curve turned upside down.
pub fn falls(x: &[f64], y: &[f64], base: f64, top: f64) -> Vec<Edge> {
    let turned: Vec<f64> = y.iter().map(|v| -v).collect();
    rises(x, &turned, -top, -base)
}

/// Where a gain is 3 dB below its highest: the corners of a filter that has no peak. `db` is in decibels.
pub fn corners(f: &[f64], db: &[f64]) -> Vec<f64> {
    below(f, db, highest(db))
}

fn highest(db: &[f64]) -> f64 {
    db.iter().copied().filter(|v| v.is_finite()).fold(f64::NEG_INFINITY, f64::max)
}

/// How far a gain has to stand over its flat part to be a peak, in decibels, and how little it may change over a tenth of a
/// decade at its end to be flat there. A first order falls by 2 dB on that way.
const PEAK: f64 = 0.1;

/// How far a flat end may lie under the top beyond what the width of the peak explains, in decibels, and still be the flat
/// part of a resonance.
const LOSS: f64 = 3.;

/// How far the peak of a second-order low-pass or high-pass stands over its flat part, in decibels, from the width of the
/// peak alone. With s = (b² - a²) / (b² + a²) of its edges a and b, 3 dB below the top, that is 10 log(1 + 1/s²), exact for
/// every Q. A band-pass goes down much further than that: its flat end is what leaks through, and no passband. None when an
/// edge of the peak is not in the range.
fn stands_over(f: &[f64], db: &[f64]) -> Option<f64> {
    let top = f[(0..f.len().min(db.len())).max_by(|a, b| db[*a].total_cmp(&db[*b]))?];
    let edges = corners(f, db);
    let (a, b) = (edges.iter().rfind(|e| **e < top)?, edges.iter().find(|e| **e > top)?);
    let s = (b * b - a * a) / (b * b + a * a);
    Some(10. * (1. + 1. / (s * s)).log10())
}

/// Of a gain with a resonance: where it is 3 dB below its flat part, which is the corner of a low-pass or a high-pass. The
/// places 3 dB below the peak are the edges of the peak, and of an LC low-pass at 10 kHz with a Q of 5 they are 8.8 and
/// 10.9 kHz where the corner is 15.4 kHz. None without a peak over a flat part, as in a band-pass, also one that is flat far
/// down its skirt.
pub fn flat_corner(f: &[f64], db: &[f64]) -> Option<f64> {
    let n = f.len().min(db.len());
    let (f, db) = (&f[..n], &db[..n]);
    if n < 3 || f[0] <= 0. || db.iter().any(|v| !v.is_finite()) || f.windows(2).any(|w| w[1] <= w[0]) {
        return None;
    }
    let tenth = 10f64.powf(0.1);
    // At each end the gain, when it is flat there.
    let low = value_at(f, db, f[0] * tenth).filter(|v| (v - db[0]).abs() < PEAK).map(|_| db[0]);
    let high = value_at(f, db, f[n - 1] / tenth).filter(|v| (v - db[n - 1]).abs() < PEAK).map(|_| db[n - 1]);
    let (level, low_pass) = match (low, high) {
        (Some(a), b) if b.is_none_or(|b| a >= b) => (a, true),
        (_, Some(b)) => (b, false),
        _ => return None,
    };
    let over = highest(db) - level;
    if over < PEAK || over > 10. * 2f64.log10() && stands_over(f, db).is_none_or(|most| over > most + LOSS) {
        return None;
    }
    // The last time it leaves the flat part, seen from there.
    let all = below(f, db, level);
    if low_pass { all.last().copied().filter(|_| db[n - 1] < level) } else { all.first().copied().filter(|_| db[0] < level) }
}

/// The words for a place 3 dB below a peak whose flat part is not known, or is elsewhere.
const EDGE: &str = "3 dB below the peak at";

/// Whether a peak may be the resonance of a low-pass or a high-pass whose flat part is not in the range: a sweep that begins
/// near it. An end that has not come down further than such a peak stands over its flat part does not say which it is, and
/// neither does one that is flat twice as far down. A band-pass that is seen down its skirts is below that at both ends.
fn only_a_peak(f: &[f64], db: &[f64]) -> bool {
    let n = f.len().min(db.len());
    let (f, db) = (&f[..n], &db[..n]);
    if n < 3 || f[0] <= 0. {
        return false;
    }
    let Some(most) = stands_over(f, db) else { return false };
    let tenth = 10f64.powf(0.1);
    [(db[0], f[0] * tenth), (db[n - 1], f[n - 1] / tenth)].into_iter().any(|(end, near)| {
        let flat = value_at(f, db, near).is_some_and(|v| (v - end).abs() < PEAK);
        let over = highest(db) - end;
        over > 10. * 2f64.log10() && over <= if flat { 2. * most + LOSS } else { most + 0.5 }
    })
}

/// What a person is told of the corners of a gain: the words, and the frequency. With a resonance the places are named as
/// what they are, 3 dB below the peak, and the corner is counted from the flat part, when that is in the range.
pub fn corner_words(f: &[f64], db: &[f64]) -> Vec<(&'static str, f64)> {
    let Some(flat) = flat_corner(f, db) else {
        let words = if only_a_peak(f, db) { EDGE } else { "−3 dB at" };
        return corners(f, db).into_iter().map(|v| (words, v)).collect();
    };
    let edges = corners(f, db).into_iter().map(|v| (EDGE, v));
    std::iter::once(("3 dB below the flat part at", flat)).chain(edges).collect()
}

/// The one −3 dB point of a gain: the corner from its flat part, else the first place 3 dB below its top. None for a peak
/// whose flat part is not in the range, for its edges are no corner.
pub fn minus_3db(f: &[f64], db: &[f64]) -> Option<f64> {
    corner_words(f, db).into_iter().next().filter(|w| w.0 != EDGE).map(|w| w.1)
}

/// Where a gain goes through 3 dB below `top`.
fn below(f: &[f64], db: &[f64], top: f64) -> Vec<f64> {
    if !top.is_finite() {
        return vec![];
    }
    // On a logarithmic axis the line between two points is straight there.
    let log: Vec<f64> = f.iter().map(|v| v.max(f64::MIN_POSITIVE).log10()).collect();
    let (up, down) = crossings(&log, db, top - 10. * 2f64.log10());
    let mut all: Vec<f64> = up.into_iter().chain(down).map(|v| 10f64.powf(v)).collect();
    all.sort_by(f64::total_cmp);
    all
}

/// The margins of a loop gain T, which is positive at low frequency: its phase there is near 0 degrees, or -90 with an
/// integrator.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Margins {
    /// Where the gain first goes down through 0 dB, in hertz.
    pub crossover: f64,
    /// 180 degrees more than the phase there.
    pub phase_margin: f64,
    /// Where the phase first goes through -180 degrees: how far below 0 dB the gain is there, and the frequency. None when
    /// the phase does not get there in this run.
    pub gain_margin: Option<(f64, f64)>,
}

/// None when the curve is no loop gain to read margins from: it starts at no more than 1 dB, its phase does not start near
/// 0, or it does not cross 0 dB. `phase` is in degrees without jumps.
pub fn margins(f: &[f64], db: &[f64], phase: &[f64]) -> Option<Margins> {
    let n = f.len().min(db.len()).min(phase.len());
    if n < 2 || !(db[0] > 1.) || !(f[0] > 0.) {
        return None;
    }
    let turns = 360. * (phase[0] / 360.).round();
    if !((phase[0] - turns).abs() <= 100.) {
        return None;
    }
    let ph = |i: usize| phase[i] - turns;
    // Where `v` goes down through `level`, between two points: the step and the part of it.
    let through = |v: &dyn Fn(usize) -> f64, level: f64| (0..n - 1).find(|&i| v(i) >= level && v(i + 1) < level).map(|i| (i, (v(i) - level) / (v(i) - v(i + 1))));
    let hz = |i: usize, part: f64| f[i] * (f[i + 1] / f[i]).powf(part);
    let (i, part) = through(&|i| db[i], 0.)?;
    let phase_margin = 180. + ph(i) + (ph(i + 1) - ph(i)) * part;
    let gain_margin = through(&ph, -180.).map(|(i, part)| (-(db[i] + (db[i + 1] - db[i]) * part), hz(i, part)));
    Some(Margins { crossover: hz(i, part), phase_margin, gain_margin })
}

/// Takes the jumps of 360 degrees out of a phase.
pub fn unwrap(degrees: &[f64]) -> Vec<f64> {
    let mut turn = 0.;
    // The last point that is a number: over one that is none the phase goes on from there.
    let mut last: Option<f64> = None;
    let mut out = Vec::with_capacity(degrees.len());
    for d in degrees {
        if d.is_finite() {
            if let Some(before) = last {
                turn -= 360. * ((d - before) / 360.).round();
            }
            last = Some(*d);
        }
        out.push(d + turn);
    }
    out
}

/// What a pulse is measured against: the mean of the first 5 % of its samples, which a pulse that has not begun leaves flat.
pub fn baseline(y: &[f64]) -> f64 {
    let n = (y.len() / 20).max(1).min(y.len());
    if y.is_empty() { 0. } else { y[..n].iter().sum::<f64>() / n as f64 }
}

/// The area between a curve and a level, above it and below it, by trapezoids. Between two samples the curve is a straight
/// line, so where it crosses the level the piece is cut there, and the sum is exact for a calculated curve. The area below
/// is a number of its own sign, so the two add up to the net area. Of a flux that rose and fell, the two lobes of the EMF
/// are N times its change each, and cancel.
pub fn lobes(x: &[f64], y: &[f64], base: f64) -> (f64, f64) {
    let (mut up, mut down) = (0., 0.);
    for i in 1..x.len().min(y.len()) {
        let (a, b, w) = (y[i - 1] - base, y[i] - base, x[i] - x[i - 1]);
        if !(a.is_finite() && b.is_finite() && w.is_finite()) {
            continue;
        }
        if a >= 0. && b >= 0. {
            up += (a + b) / 2. * w;
        } else if a <= 0. && b <= 0. {
            down += (a + b) / 2. * w;
        } else {
            // The straight piece crosses the level at a fraction of its width.
            let at = a / (a - b) * w;
            let (first, second) = (a * at / 2., b * (w - at) / 2.);
            if a > 0. { (up, down) = (up + first, down + second) } else { (down, up) = (down + first, up + second) }
        }
    }
    (up, down)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wave(f: impl Fn(f64) -> f64) -> (Vec<f64>, Vec<f64>) {
        // Uneven steps, as a simulator makes them.
        let x: Vec<f64> = (0..20_000).map(|i| (f64::from(i) + 0.3 * (f64::from(i) * 0.7).sin()) * 1e-6).collect();
        let y = x.iter().map(|t| f(*t)).collect();
        (x, y)
    }

    #[test]
    fn a_point_that_is_no_number_is_not_a_small_one() {
        let d = decibels(&[1., f64::NAN, 0.], &[0., 0., 0.]);
        assert!(d[0] == 0. && d[1].is_nan() && d[2] < -500., "{d:?}");
        let p = unwrap(&[170., f64::NAN, -170., 170.]);
        assert!(p[1].is_nan() && [p[0], p[2], p[3]] == [170., 190., 170.], "{p:?}");
    }

    #[test]
    fn max_and_min_are_of_every_curve_of_a_sweep() {
        let x = [0., 5., 0., 5.];
        let y = [0., 5., 10., 15.];
        assert_eq!(over_runs(&x, &y, 2, 0., 5.), Some((0., 15., 2)));
        assert_eq!(over_runs(&[5., 0.], &[1., 2.], 0, 0., 1.), Some((2., 2., 1)));
        assert_eq!(over_runs(&x, &y, 2, 9., 10.), None);
    }

    #[test]
    fn a_sine_measures_as_the_book_says() {
        let (x, y) = wave(|t| 1. + 2. * (std::f64::consts::TAU * 500. * t).sin());
        let m = measure(&x, &y, 0., 0.02 - 1e-9).unwrap();
        let near = |a: f64, b: f64, r: f64| assert!((a - b).abs() < r, "{a} {b}");
        near(m.peak_to_peak, 4., 1e-4);
        near(m.mean, 1., 2e-3);
        near(m.rms, (1f64 + 2.).sqrt(), 2e-3);
        near(m.frequency.unwrap(), 500., 1e-3);
        near(m.duty.unwrap(), 0.5, 1e-3);
    }

    #[test]
    fn a_step_has_a_rise_time_and_no_frequency() {
        let (x, y) = wave(|t| 1. - (-t / 1e-3).exp());
        let m = measure(&x, &y, 0., 1.).unwrap();
        // ln 9 time constants.
        assert!((m.rise.unwrap() - 2.1972e-3).abs() < 2e-6, "{:?}", m.rise);
        assert_eq!((m.frequency, m.duty), (None, None));
        assert!((value_at(&x, &y, 1e-3).unwrap() - 0.63212).abs() < 1e-4);
        assert_eq!(value_at(&x, &y, 5.), None);
        assert_eq!(measure(&[1.], &[1.], 0., 2.), None);
    }

    /// A level of a few picovolts on a 5 V step is the simulator's rounding, and is no level: it reads 0 (RC charge example).
    #[test]
    fn a_level_below_the_resolution_of_the_data_reads_zero_only_where_it_is_shown() {
        let (x, y) = wave(|t| if t < 5e-3 { 1.25e-12 } else { 5. });
        let m = measure(&x, &y, 0., 0.02).unwrap();
        // What was worked out is kept, so that a second program can hold it.
        assert!((m.settled.0.unwrap() - 1.25e-12).abs() < 1e-15, "{:?}", m.settled);
        assert_eq!(shown_level(m.settled.0.unwrap(), m.min, m.max), 0.);
        assert!((m.settled.1.unwrap() - 5.).abs() < 0.01);
        // A real small level stays.
        let (x, y) = wave(|t| if t < 5e-3 { 0.003 } else { 5. });
        let m = measure(&x, &y, 0., 0.02).unwrap();
        assert!((shown_level(m.settled.0.unwrap(), m.min, m.max) - 0.003).abs() < 1e-4);
    }

    /// A step of a system of second order, damped so that it goes 20 % over. Its own levels are 0 and 1, and the time
    /// between 0.1 and 0.9 comes from its equation, searched here and not taken from this file.
    #[test]
    fn an_overshoot_does_not_make_the_rise_longer() {
        let (z, w) = (0.455_95_f64, 2e4_f64);
        let d = (1. - z * z).sqrt();
        let step = |t: f64| if t <= 0. { 0. } else { 1. - (-z * w * t).exp() * ((w * d * t).cos() + z / d * (w * d * t).sin()) };
        let reach = |v: f64| { let (mut a, mut b) = (0., std::f64::consts::PI / (w * d)); for _ in 0..80 { let m = (a + b) / 2.; if step(m) < v { a = m } else { b = m } } a };
        let want = reach(0.9) - reach(0.1);
        let (x, y) = wave(|t| step(t - 5e-3));
        let m = measure(&x, &y, 0., 0.02).unwrap();
        assert!((m.max - 1.2).abs() < 2e-3, "{}", m.max);
        assert!((m.rise.unwrap() / want - 1.).abs() < 0.02, "{:?}, its equation says {want}", m.rise);
        assert!(m.settled.0.unwrap().abs() < 0.01 && (m.settled.1.unwrap() - 1.).abs() < 0.01, "{:?}", m.settled);
        // With noise on both levels it is the same edge.
        let y: Vec<f64> = y.iter().enumerate().map(|(i, v)| v + 0.03 * (i as f64 * 1.7).sin()).collect();
        assert!((measure(&x, &y, 0., 0.02).unwrap().rise.unwrap() / want - 1.).abs() < 0.1);
        // A ramp stays nowhere, so its ends count.
        let (x, y) = wave(|t| t);
        let m = measure(&x, &y, 0., 1.).unwrap();
        assert_eq!(m.settled, (None, None));
        assert!((m.rise.unwrap() / (0.8 * (x[x.len() - 1] - x[0])) - 1.).abs() < 1e-6);
    }

    /// What stood on the first report page made of public captures: 578 MHz for a ramp with noise, and a duty of 523 %.
    #[test]
    fn only_what_repeats_has_a_frequency() {
        let noise = |t: f64| 0.02 * (t * 9.1e6).sin() + 0.01 * (t * 3.7e6).cos();
        let of = |f: &dyn Fn(f64) -> f64| { let (x, y) = wave(f); let m = measure(&x, &y, 0., 1.).unwrap(); (m.frequency, m.duty) };
        assert_eq!(of(&|t| t * 50. + noise(t)), (None, None), "a ramp");
        assert_eq!(of(&|t| f64::from(u8::from(t > 0.01)) + noise(t)), (None, None), "one step");
        // A spike, and then one slow swing.
        assert_eq!(of(&|t| if (2e-3..2.02e-3).contains(&t) { 1. } else if t > 8e-3 { (t * 500.).sin() } else { 0. }), (None, None));
        // Pulses that do not come regularly.
        assert_eq!(of(&|t| f64::from(u8::from([1e-3, 2e-3, 7e-3, 8e-3, 15e-3].iter().any(|s| (*s..s + 4e-4).contains(&t))))), (None, None));
        // What a scope shows when somebody sets it: two and a half periods. Its own readout gives their frequency.
        let (f, d) = of(&|t| f64::from(u8::from((t * 125. + 0.2).fract() < 0.5)));
        assert!((f.unwrap() - 125.).abs() < 0.1 && (d.unwrap() - 0.5).abs() < 0.001, "{f:?} {d:?}");
        // One pulse is no period.
        assert_eq!(of(&|t| f64::from(u8::from((5e-3..9e-3).contains(&t)))), (None, None));
        // With noise on it, a square wave of 500 Hz, high for 30 %, is that.
        let (f, d) = of(&|t| f64::from(u8::from((t * 500.).fract() < 0.3)) + 5. * noise(t));
        assert!((f.unwrap() - 500.).abs() < 1. && (d.unwrap() - 0.3).abs() < 0.005, "{f:?} {d:?}");
    }

    /// Six pulses of 100 us, one a millisecond from 0.5 ms, then 1 A to the end of 20 ms, a sample every 10 us. High are
    /// 6 x 10 samples and the 1351 from 6.5 ms on: by trapezoids 14.105 ms of 20 ms (worked out in Python), 0.70525 A.
    /// Over the pulses alone it read 0.1 A.
    #[test]
    fn pulses_that_stop_are_no_cycle_to_take_the_mean_of() {
        let x: Vec<f64> = (0..=2000).map(|i| f64::from(i) * 1e-5).collect();
        let y: Vec<f64> = (0..=2000).map(|i| f64::from(u8::from(i >= 650 || (i >= 50 && (i - 50) % 100 < 10)))).collect();
        let m = capture(&x, &y).unwrap();
        assert!((m.mean - 0.70525).abs() < 1e-9, "{}", m.mean);
        assert!((m.rms - 0.70525f64.sqrt()).abs() < 1e-9, "{}", m.rms);
        assert_eq!((m.frequency, m.duty, m.periods), (None, None, 0));
    }

    /// 5 V for half of each ms, 2.5 ms long: the mean of a period is 2.5 V and its RMS 5 / sqrt(2), and over the 2.5 ms 3 V.
    #[test]
    fn a_run_that_ends_within_a_period_has_the_mean_of_whole_periods() {
        let (mut x, mut y) = (vec![], vec![]);
        for k in 0..3 {
            let t = f64::from(k) * 1e-3;
            for (at, v) in [(0., 0.), (1e-9, 5.), (0.5e-3, 5.), (0.5e-3 + 1e-9, 0.)] {
                x.push(t + at);
                y.push(v);
            }
        }
        // The last period is cut in its high half.
        x.truncate(11);
        y.truncate(11);
        let m = measure(&x, &y, 0., 1.).unwrap();
        assert!((m.mean - 2.5).abs() < 1e-4 && (m.rms - 5. / 2f64.sqrt()).abs() < 1e-4, "{m:?}");
        let (m, c) = (m.mean, capture(&x, &y).unwrap().mean);
        assert!((m - c).abs() < 1e-9, "{m} {c}");
    }

    /// Down from 5 V to 0 V in 100 us, a sample every 10 us, from 200 us on: 90 % at 210 us and 10 % at 290 us (by hand).
    #[test]
    fn a_fall_is_a_rise_upside_down() {
        let x: Vec<f64> = (0..60).map(|i| f64::from(i) * 1e-5).collect();
        let y: Vec<f64> = (0..60).map(|i| (5. - 0.5 * f64::from(i - 20)).clamp(0., 5.)).collect();
        let f = falls(&x, &y, 0., 5.);
        assert!(f.len() == 1 && (f[0].time - 80e-6).abs() < 1e-12 && (f[0].at - 210e-6).abs() < 1e-12 && f[0].on >= 2, "{f:?}");
        assert!(rises(&x, &y, 0., 5.).is_empty());
    }

    /// An edge between two samples: nobody can say how long it took.
    #[test]
    fn an_edge_between_two_samples_says_so() {
        let x: Vec<f64> = (0..100).map(|i| f64::from(i) * 40e-12).collect();
        let y: Vec<f64> = (0..100).map(|i| if i < 50 { 0. } else { 1. }).collect();
        let (n, most) = measure(&x, &y, 0., 1.).unwrap().edge.unwrap();
        assert!(n == 0 && (most - 40e-12).abs() < 1e-18, "{n} {most}");
    }

    #[test]
    fn a_band_pass_has_two_corners_and_a_phase_has_no_jumps() {
        let f: Vec<f64> = (0..400).map(|i| 10f64.powf(f64::from(i) / 100.)).collect();
        // High pass at 10 Hz and low pass at 1 kHz.
        let db: Vec<f64> = f.iter().map(|f| -10. * (1. + (10. / f).powi(2)).log10() - 10. * (1. + (f / 1000.).powi(2)).log10()).collect();
        let c = corners(&f, &db);
        assert!(c.len() == 2 && (c[0] - 10.).abs() < 0.3 && (c[1] - 1000.).abs() < 25., "{c:?}");
        assert_eq!(unwrap(&[170., -170., -150., 170.]), [170., 190., 210., 170.]);
    }

    /// An LC low-pass at 10 kHz with a Q of 5, from its equation: 3 dB below its gain at low frequency at 15.43 kHz, and 3 dB
    /// below its peak of 14 dB at 8.84 and 10.86 kHz (searched in Python).
    #[test]
    fn the_corner_of_a_resonant_low_pass_is_counted_from_its_flat_part() {
        let f: Vec<f64> = (0..=3000).map(|i| 10f64.powf(2. + f64::from(i) / 1000.)).collect();
        let gain = |r: f64| -10. * ((1. - r * r).powi(2) + (r / 5.).powi(2)).log10();
        let db: Vec<f64> = f.iter().map(|f| gain(f / 1e4)).collect();
        assert!((flat_corner(&f, &db).unwrap() / 15_427.7 - 1.).abs() < 1e-3);
        let said = corner_words(&f, &db);
        let want = [("3 dB below the flat part at", 15_427.7), ("3 dB below the peak at", 8_837.4), ("3 dB below the peak at", 10_858.2)];
        assert!(said.len() == 3 && said.iter().zip(want).all(|(a, b)| a.0 == b.0 && (a.1 / b.1 - 1.).abs() < 1e-3), "{said:?}");
        // The same turned round is a high-pass, here at 1 kHz: 1 kHz / 1.54277.
        let db: Vec<f64> = f.iter().map(|f| gain(1e3 / f)).collect();
        assert!((flat_corner(&f, &db).unwrap() / 648.18 - 1.).abs() < 1e-3);
        // A band-pass has no flat part, and a first order no peak: both are as they were.
        let db: Vec<f64> = f.iter().map(|f| -10. * (1. + 25. * (f / 1e4 - 1e4 / f).powi(2)).log10()).collect();
        assert!(flat_corner(&f, &db).is_none() && corner_words(&f, &db).iter().all(|w| w.0 == "−3 dB at"));
        let db: Vec<f64> = f.iter().map(|f| -10. * (1. + (f / 1e4).powi(2)).log10()).collect();
        assert!(flat_corner(&f, &db).is_none() && corner_words(&f, &db).len() == 1);
    }

    /// The LC low-pass of 10 kHz with a Q of 5, swept from 2 kHz, where it is at +0.35 dB and rises: its flat part is not in
    /// the range. In Python it is 3 dB below its peak at 8837.3 and 10858.2 Hz, and neither is its corner.
    #[test]
    fn a_resonance_without_its_flat_part_has_edges_and_no_corner() {
        let gain = |r: f64| -10. * ((1. - r * r).powi(2) + (r / 5.).powi(2)).log10();
        let f: Vec<f64> = (0..=340).map(|i| 2e3 * 10f64.powf(f64::from(i) / 200.)).collect();
        let db: Vec<f64> = f.iter().map(|f| gain(f / 1e4)).collect();
        let said = corner_words(&f, &db);
        assert!(said.len() == 2 && said.iter().zip([8837.3, 10_858.2]).all(|(a, b)| a.0 == "3 dB below the peak at" && (a.1 / b - 1.).abs() < 1e-3), "{said:?}");
        assert_eq!(minus_3db(&f, &db), None);
        // Turned round, a high-pass at 1 kHz swept up to 5 kHz.
        let f: Vec<f64> = (0..=340).map(|i| 5e3 / 10f64.powf(f64::from(340 - i) / 200.)).collect();
        let db: Vec<f64> = f.iter().map(|f| gain(1e3 / f)).collect();
        assert!(minus_3db(&f, &db).is_none() && corner_words(&f, &db).len() == 2);
        // An amplifier from 16 Hz to 5 kHz, seen from 10 Hz, 5.5 dB down there, has its two corners.
        let f: Vec<f64> = (0..=400).map(|i| 10f64.powf(1. + f64::from(i) / 100.)).collect();
        let db: Vec<f64> = f.iter().map(|f| -10. * (1. + (16. / f).powi(2)).log10() - 10. * (1. + (f / 5e3).powi(2)).log10()).collect();
        let said = corner_words(&f, &db);
        assert!(said.len() == 2 && said.iter().all(|w| w.0 == "−3 dB at") && (minus_3db(&f, &db).unwrap() / 16. - 1.).abs() < 0.02, "{said:?}");
    }

    /// 10 kohm into 31.83 mH beside 7.958 nF with 100 ohm: a band-pass at 10 kHz, flat at -40 dB over 1 MHz because of the
    /// 100 ohm. From its equation in Python it is 3 dB below its top at 8788.5 and 11267.9 Hz. 350 Hz was called its corner.
    #[test]
    fn a_band_pass_with_a_floor_has_no_corner_on_its_skirt() {
        let f: Vec<f64> = (0..=600).map(|i| 10f64.powf(1. + f64::from(i) / 100.)).collect();
        let db: Vec<f64> = f.iter().map(|f| {
            let w = std::f64::consts::TAU * f;
            // Both branches as admittances, and the divider 1 / (1 + R1 Y).
            let (r, x) = (100_f64, -1. / (w * 7.958e-9));
            let (g, b) = (r / (r * r + x * x), -x / (r * r + x * x) - 1. / (w * 31.83e-3));
            -20. * (1. + 1e4 * g).hypot(1e4 * b).log10()
        }).collect();
        assert!((db[600] + 40.).abs() < 0.1, "the floor: {}", db[600]);
        assert_eq!(flat_corner(&f, &db), None);
        let said = corner_words(&f, &db);
        assert!(said.len() == 2 && said.iter().zip([8788.5, 11_267.9]).all(|(a, b)| a.0 == "−3 dB at" && (a.1 / b - 1.).abs() < 1e-3), "{said:?}");
    }

    /// A magnet falls through a coil: the flux is Φ0 exp(−((t − t0)/s)²), Φ0 = 2.0e-6 Wb, s = 20 ms, 200 turns, and the EMF is
    /// −N dΦ/dt. Each lobe has the area N Φ0 = 4.0e-4 V·s, and the two cancel.
    #[test]
    fn the_two_lobes_of_a_falling_magnet_are_n_times_the_flux_each() {
        let (n, phi0, s, t0) = (200., 2.0e-6, 20e-3, 0.1);
        let x: Vec<f64> = (0..2000).map(|i| f64::from(i) * 0.2 / 1999.).collect();
        let y: Vec<f64> = x.iter().map(|t| { let u = (t - t0) / s; n * phi0 * 2. * u / s * (-u * u).exp() }).collect();
        let (up, down) = lobes(&x, &y, baseline(&y));
        assert!((up - 4.0e-4).abs() < 0.005 * 4.0e-4, "{up}");
        assert!((-down - 4.0e-4).abs() < 0.005 * 4.0e-4, "{down}");
        assert!((up + down).abs() < 1e-6 * 4.0e-4, "they cancel: {}", up + down);
    }

    /// 1 V over 10 ms, half a sine: 2 A T / π with T the length of the lobe. Uneven steps, as a simulator makes them.
    #[test]
    fn a_half_sine_has_its_area_and_a_cut_at_the_level_is_exact() {
        let x: Vec<f64> = (0..=10_000).map(|i| (f64::from(i) + 0.3 * (f64::from(i) * 0.7).sin() * if i == 0 || i == 10_000 { 0. } else { 1. }) * 1e-6).collect();
        let y: Vec<f64> = x.iter().map(|t| (std::f64::consts::PI * t / 10e-3).sin()).collect();
        let (up, down) = lobes(&x, &y, 0.);
        let want = 2. * 1. * 10e-3 / std::f64::consts::PI;
        assert!((up - want).abs() < 1e-4 * want, "{up} {want}");
        assert!(down.abs() < 1e-9, "{down}");
        // A straight line from −1 to 1 over 2 s crosses 0 at 1 s: a triangle of 0.5 above and 0.5 below.
        let (up, down) = lobes(&[0., 2.], &[-1., 1.], 0.);
        assert!((up - 0.5).abs() < 1e-12 && (down + 0.5).abs() < 1e-12, "{up} {down}");
    }
}
