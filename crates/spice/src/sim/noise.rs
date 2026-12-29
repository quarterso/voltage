//! Noise (`.noise`), transfer function (`.tf`) and Fourier (`.four`). Each starts from the small-signal equations of
//! the point of rest, the ones AC uses.
//!
//! Noise: every part that makes noise is a small current source between two nodes with a density in A^2/Hz. The
//! equations are solved once for the transpose, with a unit at the output: the answer at each node is then the
//! voltage at the output for 1 A put in there (the adjoint method), so one solve serves every source. The densities
//! add as powers, each times the square of its own gain.
//!
//! Where the numbers can be checked by hand (see `tests/noise_four_tf.rs`):
//! - a resistor: 4kT/R in A^2/Hz, so a resistor alone has 4kTR in V^2/Hz across itself,
//! - an RC low-pass: 4kTR / (1 + (2 pi f R C)^2) in V^2/Hz, and kT/C in V^2 over all frequencies,
//! - a pure sine has harmonics near 0, a clipped one the series of its cut,
//! - a divider and an inverting amplifier have transfer function, input and output resistance by their resistors.
//!
//! Not compared with a live ngspice run: ngspice is not installed on the machine this was written on.

use super::*;

/// Boltzmann's constant, J/K, and the charge of an electron, C (CODATA 2018, exact).
const BOLTZMANN: f64 = 1.380_649e-23;
const CHARGE: f64 = 1.602_176_634e-19;

/// One source of noise: a current between two nodes with a density of `white + flick / f` in A^2/Hz. With `p` = 0 and
/// `q` the equation of a branch it is a voltage in series there, in V^2/Hz.
struct Noisy {
    part: String,
    p: usize,
    q: usize,
    white: f64,
    /// The density at 1 Hz of the part that falls as 1/f.
    flick: f64,
}

impl Noisy {
    fn density(&self, f: f64) -> f64 {
        self.white + self.flick / f
    }
}

impl Sim<'_> {
    /// The ground-to-node voltage at a node of the solved point of rest.
    fn at(&self, u: usize) -> f64 {
        self.x[u]
    }

    /// Everything that makes noise at the point of rest.
    fn noisy(&self) -> Vec<Noisy> {
        let kt = BOLTZMANN * (self.temp_c + ZERO_C);
        let mut out = vec![];
        let mut add = |part: &str, p: usize, q: usize, white: f64, flick: f64| {
            if p != q && (white > 0. || flick > 0.) && white.is_finite() && flick.is_finite() {
                out.push(Noisy { part: part.to_string(), p, q, white, flick });
            }
        };
        for (p, r) in self.c.parts.iter().zip(&self.ready) {
            let v = &p.nodes;
            match (&p.kind, r) {
                (Kind::R(ohms), _) => {
                    let r = ohms.at(self.temp_c);
                    if r > 0. && r.is_finite() {
                        add(&p.name, v[0], v[1], 4. * kt / r, 0.);
                    }
                }
                (Kind::D { .. }, Ready::Diode { d, inner, .. }) => {
                    let (i, _) = d.current(self.at(*inner) - self.at(v[1]));
                    add(&p.name, v[0], *inner, 4. * kt * d.gs, 0.);
                    add(&p.name, *inner, v[1], 2. * CHARGE * i.abs(), d.kf * i.abs().powf(d.af));
                }
                (Kind::Q { .. }, Ready::Bjt { q, sign, c, b, e, .. }) => {
                    let s = *sign;
                    let k = q.point(s * (self.at(*b) - self.at(*e)), s * (self.at(*b) - self.at(*c)));
                    add(&p.name, v[0], *c, 4. * kt * q.grc, 0.);
                    add(&p.name, v[2], *e, 4. * kt * q.gre, 0.);
                    add(&p.name, v[1], *b, 4. * kt / k.rb.max(1e-6), 0.);
                    add(&p.name, *c, *e, 2. * CHARGE * k.ic.v.abs(), 0.);
                    add(&p.name, *b, *e, 2. * CHARGE * k.ib.v.abs(), q.kf * k.ib.v.abs().powf(q.af));
                }
                (Kind::M { .. }, Ready::Mos { m, sign, d, s, .. }) => {
                    let (g, bulk, sg) = (v[1], v[3], *sign);
                    let (gs, ds, bs) = (sg * (self.at(g) - self.at(*s)), sg * (self.at(*d) - self.at(*s)), sg * (self.at(bulk) - self.at(*s)));
                    let id = if ds >= 0. { m.channel(gs, ds, bs).id } else { m.channel(gs - ds, -ds, bs - ds).id };
                    let gm = id.d[0];
                    add(&p.name, v[0], *d, 4. * kt * m.grd, 0.);
                    add(&p.name, v[2], *s, 4. * kt * m.grs, 0.);
                    // The channel is 2/3 of the thermal noise of its transconductance, as in SPICE's first MOSFET.
                    // Flicker noise as ngspice's MOS1 with NLEV 0 (mos1noi.c): KF * |Id|^AF / (f * Leff^2 * Cox').
                    let flick = if m.kf > 0. && m.flicker > 0. { m.kf * id.v.abs().powf(m.af) / m.flicker } else { 0. };
                    add(&p.name, *d, *s, 4. * kt * 2. / 3. * gm.abs(), flick);
                }
                // The resistance inside a source or a coil (Rser) stands in the equation of its branch. Its noise is a
                // voltage there, 4kTR in V^2/Hz, and `p` = 0 with `q` = that equation reads its gain to the output.
                (Kind::V(s), Ready::Branch(at)) if s.rser > 0. => add(&p.name, 0, *at, 4. * kt * s.rser, 0.),
                (Kind::L { rser, .. }, Ready::Coil { at, .. }) if *rser > 0. => add(&p.name, 0, *at, 4. * kt * rser, 0.),
                // A switch at rest is a resistance.
                (Kind::S { p: a, n: b, .. }, Ready::Switch { model, state }) => {
                    let (g, _) = switch(model, model.vt, model.vh, self.at(*a) - self.at(*b), self.switch[*state], &mut false);
                    add(&p.name, v[0], v[1], 4. * kt * g, 0.);
                }
                (Kind::W { by, .. }, Ready::Switch { model, state }) => {
                    let through = match self.ready[*by] { Ready::Branch(at) | Ready::Coil { at, .. } => self.at(at), _ => 0. };
                    let (g, _) = switch(model, model.it, model.ih, through, self.switch[*state], &mut false);
                    add(&p.name, v[0], v[1], 4. * kt * g, 0.);
                }
                _ => {}
            }
        }
        out
    }

    /// The small-signal equations at rest: the slopes, and the capacitances on the side.
    fn small(&mut self) -> Result<(Vec<(usize, usize, f64)>, Vec<(usize, usize, f64)>), Fault> {
        self.rest()?;
        let (mut g, mut b) = (Matrix::new(self.size), vec![0.; self.size]);
        let (_, caps) = self.load(&mut g, &mut b, Mode::Small)?;
        let mut flat = vec![];
        g.each(|r, c, v| flat.push((r, c, v)));
        Ok((flat, caps))
    }

    fn source_index(&self, name: &str) -> Result<usize, Fault> {
        self.c
            .parts
            .iter()
            .position(|p| p.name.eq_ignore_ascii_case(name) && matches!(p.kind, Kind::V(_) | Kind::I(_)))
            .ok_or_else(|| Fault::new(0, name, format!("{name} is not a voltage or current source of this circuit.")))
    }

    /// The right-hand side of one volt or one ampere from the source.
    fn unit_drive(&self, src: usize) -> Vec<C64> {
        let mut d = vec![C64::real(0.); self.size];
        if let Ready::Branch(at) = self.ready[src] {
            d[at - 1] = C64::real(1.);
        } else {
            for (u, sign) in [(self.c.parts[src].nodes[0], -1.), (self.c.parts[src].nodes[1], 1.)] {
                if u > 0 {
                    d[u - 1] = C64::real(sign);
                }
            }
        }
        d
    }

    fn label(&self, (a, b): (usize, usize)) -> String {
        if b == 0 { format!("V({})", self.c.nodes[a]) } else { format!("V({},{})", self.c.nodes[a], self.c.nodes[b]) }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn noise(&mut self, out: (usize, usize), src: &str, scale: &Scale, points: usize, from: f64, to: f64, stop: &AtomicBool) -> Result<Vec<Plot>, Fault> {
        let (flat, caps) = self.small()?;
        let src_at = self.source_index(src)?;
        let from_current = matches!(self.c.parts[src_at].kind, Kind::I(_));
        let drive = self.unit_drive(src_at);
        let sources = self.noisy();
        let mut parts: Vec<String> = vec![];
        for s in &sources {
            if !parts.contains(&s.part) {
                parts.push(s.part.clone());
            }
        }
        let count = {
            let decades = (to / from).log10();
            match scale {
                Scale::Decade => (decades * points as f64).round() as usize + 1,
                Scale::Octave => (decades / std::f64::consts::LOG10_2 * points as f64).round() as usize + 1,
                Scale::Linear => points,
            }
            .clamp(1, MOST_POINTS)
        };
        let (mut x, mut onoise, mut inoise) = (vec![], vec![], vec![]);
        let mut each: Vec<Vec<f64>> = vec![vec![]; parts.len()];
        let mut m = Matrix::<C64>::new(self.size);
        for k in 0..count {
            if stop.load(Ordering::Relaxed) {
                return Err(Fault::new(0, "", "stopped"));
            }
            let part = if count > 1 { k as f64 / (count - 1) as f64 } else { 0. };
            let f = if *scale == Scale::Linear { from + (to - from) * part } else { from * (to / from).powf(part) };
            let w = std::f64::consts::TAU * f;
            let fill = |m: &mut Matrix<C64>| {
                m.clear();
                for &(r, c, v) in &flat {
                    m.add(r, c, C64::real(v));
                }
                for &(r, c, v) in &caps {
                    m.add(r, c, C64 { re: 0., im: w * v });
                }
            };
            // The gain from the source to the output, and from each noise source to the output.
            fill(&mut m);
            let mut mt = m.transposed();
            let mut v = drive.clone();
            m.solve(&mut v).map_err(|s| self.stuck(s.unknown + 1))?;
            let node = |v: &[C64], u: usize| if u > 0 { v[u - 1] } else { C64::real(0.) };
            let gain = node(&v, out.0) - node(&v, out.1);
            let mut z = vec![C64::real(0.); self.size];
            for (u, sign) in [(out.0, 1.), (out.1, -1.)] {
                if u > 0 {
                    z[u - 1] = z[u - 1] + C64::real(sign);
                }
            }
            mt.solve(&mut z).map_err(|s| self.stuck(s.unknown + 1))?;
            let mut total = 0.;
            let mut by = vec![0.; parts.len()];
            for s in &sources {
                let h = node(&z, s.q) - node(&z, s.p);
                let power = s.density(f) * (h.re * h.re + h.im * h.im);
                total += power;
                by[parts.iter().position(|n| *n == s.part).unwrap_or(0)] += power;
            }
            x.push(f);
            // Densities are powers; what is shown is the square root of the power: V/sqrt(Hz).
            onoise.push(total.sqrt());
            inoise.push(if gain.abs() > 0. { total.sqrt() / gain.abs() } else { f64::INFINITY });
            for (e, p) in each.iter_mut().zip(by) {
                e.push(p.sqrt());
            }
        }
        let (curve_unit, total_unit) = if from_current { ("A/√Hz", "A") } else { ("V/√Hz", "V") };
        let one = |name: String, unit, values: Vec<f64>| Series { name, unit, values, imag: vec![], inner: false };
        let mut series = vec![one("onoise".into(), "V/√Hz", onoise.clone()), one("inoise".into(), curve_unit, inoise.clone())];
        // The share of a part inside a subcircuit is not listed, as its curves are not.
        let inside = |n: &str| self.c.parts.iter().any(|p| p.inner && p.name == n);
        series.extend(parts.iter().zip(&each).map(|(n, v)| Series { inner: inside(n), ..one(format!("onoise_{n}"), "V/√Hz", v.clone()) }));
        // What each adds up to over the band: the power between two points of the grid is taken as falling along a power
        // law of the frequency, S = S0 (f/f0)^a, which is exact for white noise and for 1/f and what ngspice does, then
        // the square root of the sum.
        let band = |y: &[f64]| -> f64 {
            let mut sum = 0.;
            for i in 1..x.len() {
                let (f0, f1, s0, s1) = (x[i - 1], x[i], y[i - 1] * y[i - 1], y[i] * y[i]);
                sum += if s0 > 0. && s1 > 0. && f1 > f0 {
                    let a = (s1 / s0).ln() / (f1 / f0).ln();
                    if (a + 1.).abs() < 1e-9 { s0 * f0 * (f1 / f0).ln() } else { s0 * f0 / (a + 1.) * ((f1 / f0).powf(a + 1.) - 1.) }
                } else {
                    0.5 * (s0 + s1) * (f1 - f0)
                };
            }
            sum.sqrt()
        };
        let mut totals = vec![one("onoise_total".into(), "V", vec![band(&onoise)]), one("inoise_total".into(), total_unit, vec![band(&inoise)])];
        totals.extend(parts.iter().zip(&each).map(|(n, v)| Series { inner: inside(n), ..one(format!("onoise_total_{n}"), "V", vec![band(v)]) }));
        Ok(vec![
            Plot { title: "Noise", axis: "Frequency".into(), axis_unit: "Hz", log: *scale != Scale::Linear, x, series, curve: count, outer: None },
            Plot { title: "Noise totals", axis: String::new(), axis_unit: "", log: false, x: vec![0.], series: totals, curve: 1, outer: None },
        ])
    }

    /// Gain from a source to an output, the resistance the source sees, and the resistance seen at the output, at rest.
    pub(super) fn tf(&mut self, out: (usize, usize), src: &str) -> Result<Vec<Plot>, Fault> {
        let (flat, _) = self.small()?;
        let src_at = self.source_index(src)?;
        let name = self.c.parts[src_at].name.clone();
        let solve = |this: &Self, mut rhs: Vec<C64>| -> Result<Vec<C64>, Fault> {
            let mut m = Matrix::<C64>::new(this.size);
            for &(r, c, v) in &flat {
                m.add(r, c, C64::real(v));
            }
            m.solve(&mut rhs).map_err(|s| this.stuck(s.unknown + 1))?;
            Ok(rhs)
        };
        let node = |v: &[C64], u: usize| if u > 0 { v[u - 1].re } else { 0. };
        // The source on its own, with 1 V or 1 A.
        let v = solve(self, self.unit_drive(src_at))?;
        let gain = node(&v, out.0) - node(&v, out.1);
        let (from_current, rin) = match (&self.c.parts[src_at].kind, &self.ready[src_at]) {
            // The current of a source is counted into its plus end, so what it gives is its negative.
            (_, Ready::Branch(at)) => (false, if v[at - 1].re == 0. { f64::INFINITY } else { -1. / v[at - 1].re }),
            _ => (true, node(&v, self.c.parts[src_at].nodes[1]) - node(&v, self.c.parts[src_at].nodes[0])),
        };
        // Every source off, and 1 A put into the output.
        let mut push = vec![C64::real(0.); self.size];
        for (u, sign) in [(out.0, 1.), (out.1, -1.)] {
            if u > 0 {
                push[u - 1] = C64::real(sign);
            }
        }
        let v = solve(self, push)?;
        let rout = node(&v, out.0) - node(&v, out.1);
        let label = self.label(out);
        let one = |name: String, unit, value| Series { name, unit, values: vec![value], imag: vec![], inner: false };
        Ok(vec![Plot {
            title: "Transfer function",
            axis: String::new(),
            axis_unit: "",
            log: false,
            x: vec![0.],
            series: vec![one(format!("{label}/{name}"), if from_current { "V/A" } else { "V/V" }, gain), one(format!("Rin({name})"), "Ω", rin), one(format!("Rout({label})"), "Ω", rout)],
            curve: 1,
            outer: None,
        }])
    }
}

/// The harmonics of the last periods of a run in time. `run` is the run it reads, the last one in time before this
/// line. The first period of a run is usually the settling, so the last ones are read, as every SPICE does.
pub(super) fn four(c: &Circuit, run: Option<&Plot>, freq: f64, harmonics: usize, periods: usize, outs: &[(usize, usize)]) -> Result<Vec<Plot>, Fault> {
    let Some(run) = run else {
        return Err(Fault::new(0, ".four", ".four reads the harmonics of a run in time, and there is none before it. Add a .tran line, long enough for a few periods."));
    };
    let end = *run.x.last().unwrap_or(&0.);
    let span = periods as f64 / freq;
    let begin = end - span;
    if begin < run.x[0] - 1e-12 * end.abs() {
        return Err(Fault::new(0, ".four", format!("The run is {} s long and {periods} period{} of {freq} Hz are {span} s. Run it longer, or ask for fewer periods.", end - run.x[0], if periods == 1 { "" } else { "s" })));
    }
    let (mut table, mut totals) = (vec![], vec![Series { name: "fundamental".into(), unit: "Hz", values: vec![freq], imag: vec![], inner: false }]);
    let harmonic: Vec<f64> = (1..=harmonics).map(|h| h as f64).collect();
    for &(a, b) in outs {
        let label = if b == 0 { format!("V({})", c.nodes[a]) } else { format!("V({},{})", c.nodes[a], c.nodes[b]) };
        let curve = |u: usize| -> Result<Option<&Series>, Fault> { if u == 0 { Ok(None) } else { run.get(&format!("V({})", c.nodes[u])).map(Some).ok_or_else(|| Fault::new(0, ".four", format!("The run has no curve for V({}).", c.nodes[u]))) } };
        let (ya, yb) = (curve(a)?, curve(b)?);
        // Two points at one time (the two ends of a sharp edge) would divide by nothing: the later one stays.
        let (mut tx, mut y): (Vec<f64>, Vec<f64>) = (vec![], vec![]);
        for i in 0..run.x.len() {
            let v = ya.map_or(0., |s| s.values[i]) - yb.map_or(0., |s| s.values[i]);
            if tx.last() == Some(&run.x[i]) {
                *y.last_mut().unwrap_or(&mut 0.) = v;
            } else {
                tx.push(run.x[i]);
                y.push(v);
            }
        }
        // The curve, made finer where it is smooth, then its integrals against cos and sin worked out exactly for
        // straight pieces. A sampled sum would put a sharp edge up to half a sample off, and with it the phase.
        let (u, v) = refine(&tx, &y, begin, end);
        let w0 = std::f64::consts::TAU * freq;
        let dc = (1..u.len()).map(|i| 0.5 * (v[i] + v[i - 1]) * (u[i] - u[i - 1])).sum::<f64>() / span;
        let (mut cos, mut sin) = (vec![0.; harmonics + 1], vec![0.; harmonics + 1]);
        for k in 1..=harmonics {
            let w = k as f64 * w0;
            for i in 1..u.len() {
                let (u0, u1, y0, y1) = (u[i - 1], u[i], v[i - 1], v[i]);
                if u1 <= u0 {
                    continue;
                }
                let slope = (y1 - y0) / (u1 - u0);
                let ((s0, c0), (s1, c1)) = ((w * u0).sin_cos(), (w * u1).sin_cos());
                cos[k] += (y1 * s1 - y0 * s0) / w + slope * (c1 - c0) / (w * w);
                sin[k] += -(y1 * c1 - y0 * c0) / w + slope * (s1 - s0) / (w * w);
            }
        }
        // x = dc + the sum of mag * sin(k w t + phase): the phase of a sine is 0, as in ngspice (LTspice counts from the cosine).
        let size: Vec<f64> = (1..=harmonics).map(|k| 2. / span * cos[k].hypot(sin[k])).collect();
        let phase: Vec<f64> = (1..=harmonics).map(|k| cos[k].atan2(sin[k]).to_degrees()).collect();
        let one = size[0];
        let thd = if one > 0. { 100. * size[1..].iter().map(|m| m * m).sum::<f64>().sqrt() / one } else { f64::NAN };
        let s = |name: String, unit, values: Vec<f64>| Series { name, unit, values, imag: vec![], inner: false };
        table.push(s(label.clone(), "V", size.clone()));
        table.push(s(format!("{label} normalized"), "", size.iter().map(|m| if one > 0. { m / one } else { f64::NAN }).collect()));
        table.push(s(format!("{label} phase"), "°", phase));
        totals.push(s(format!("DC({label})"), "V", vec![dc]));
        totals.push(s(format!("THD({label})"), "%", vec![thd]));
    }
    Ok(vec![
        Plot { title: "Fourier", axis: "Harmonic".into(), axis_unit: "", log: false, x: harmonic, series: table, curve: harmonics, outer: None },
        Plot { title: "Fourier totals", axis: String::new(), axis_unit: "", log: false, x: vec![0.], series: totals, curve: 1, outer: None },
    ])
}

/// The value at `t` of the curve: through the four points around it when they are spread evenly, else straight between
/// the two around it. Points that crowd together (the two ends of a sharp edge) would throw a curve through four
/// points far off.
fn cubic(x: &[f64], y: &[f64], t: f64) -> f64 {
    let n = x.len();
    if n < 2 {
        return y.last().copied().unwrap_or(0.);
    }
    let i = x.partition_point(|v| *v < t).clamp(1, n - 1);
    let h = x[i] - x[i - 1];
    let line = || if h > 0. { y[i - 1] + (y[i] - y[i - 1]) * (t - x[i - 1]) / h } else { y[i] };
    if i < 2 || i + 1 >= n || h <= 0. {
        return line();
    }
    let even = |d: f64| d > h / 3. && d < 3. * h;
    if !(even(x[i - 1] - x[i - 2]) && even(x[i + 1] - x[i])) {
        return line();
    }
    let lo = i - 2;
    let mut sum = 0.;
    for a in lo..lo + 4 {
        let mut w = 1.;
        for b in lo..lo + 4 {
            if a != b {
                w *= (t - x[b]) / (x[a] - x[b]);
            }
        }
        sum += w * y[a];
    }
    sum
}

/// The points of the curve from `begin` to `end`, with the time counted from `begin`, and between the points of a smooth
/// stretch seven more that the curve through four points gives. Straight pieces and sharp edges keep their own points.
fn refine(x: &[f64], y: &[f64], begin: f64, end: f64) -> (Vec<f64>, Vec<f64>) {
    let (mut u, mut v) = (vec![0.], vec![cubic(x, y, begin)]);
    let mut prev = begin;
    let first = x.partition_point(|t| *t <= begin);
    for i in first..x.len() {
        let t = x[i].min(end);
        for j in 1..8 {
            let at = prev + (t - prev) * j as f64 / 8.;
            u.push(at - begin);
            v.push(cubic(x, y, at));
        }
        u.push(t - begin);
        v.push(if x[i] > end { cubic(x, y, end) } else { y[i] });
        prev = t;
        if x[i] >= end {
            break;
        }
    }
    (u, v)
}
