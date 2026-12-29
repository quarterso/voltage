//! A curve through measured points: which numbers fit best, how sure they are, and whether the curve is the right kind
//! at all.

/// One kind of curve. The names of its numbers are those in the formula.
pub struct Model {
    pub name: &'static str,
    pub formula: &'static str,
    pub numbers: &'static [&'static str],
    /// It is a sum of its numbers, each times something, so its slopes are known exactly.
    sum: bool,
    /// The power of the unit of x in each number: -1 for a rate, 1 for a place or a width. Empty for a sum, which needs no step.
    per_x: &'static [i32],
    at: fn(&[f64], f64) -> f64,
    /// Where the search begins.
    start: fn(&[f64], &[f64]) -> Vec<f64>,
}

fn ends(x: &[f64]) -> (f64, f64) {
    x.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| (a.min(*v), b.max(*v)))
}

/// A line through some points, as the beginning of other searches: its height at 0 and its slope.
fn straight(x: impl Iterator<Item = (f64, f64)>) -> (f64, f64) {
    let (mut n, mut sx, mut sy, mut sxx, mut sxy) = (0., 0., 0., 0., 0.);
    for (a, b) in x.filter(|p| p.0.is_finite() && p.1.is_finite()) {
        (n, sx, sy, sxx, sxy) = (n + 1., sx + a, sy + b, sxx + a * a, sxy + a * b);
    }
    let d = n * sxx - sx * sx;
    if d.abs() < 1e-300 { (if n > 0. { sy / n } else { 0. }, 0.) } else { let m = (n * sxy - sx * sy) / d; ((sy - m * sx) / n, m) }
}

pub const MODELS: &[Model] = &[
    Model { name: "Line", formula: "a + b x", numbers: &["a", "b"], sum: true, per_x: &[], at: |p, x| p[0] + p[1] * x, start: |x, y| { let (a, b) = straight(x.iter().copied().zip(y.iter().copied())); vec![a, b] } },
    Model { name: "Parabola", formula: "a + b x + c x²", numbers: &["a", "b", "c"], sum: true, per_x: &[], at: |p, x| p[0] + x * (p[1] + x * p[2]), start: |_, _| vec![0.; 3] },
    Model { name: "Cubic", formula: "a + b x + c x² + d x³", numbers: &["a", "b", "c", "d"], sum: true, per_x: &[], at: |p, x| p[0] + x * (p[1] + x * (p[2] + x * p[3])), start: |_, _| vec![0.; 4] },
    Model {
        name: "Exponential",
        formula: "a e^(b x) + c",
        numbers: &["a", "b", "c"],
        sum: false,
        per_x: &[0, -1, 0],
        at: |p, x| p[0] * (p[1] * x).exp() + p[2],
        start: |x, y| {
            // The value it tends to lies a little past the end that is flatter.
            let n = y.len();
            let (lo, hi) = ends(y);
            let k = (n / 8).max(1);
            let (first, last) = ((y[k.min(n - 1)] - y[0]).abs(), (y[n - 1] - y[n - 1 - k.min(n - 1)]).abs());
            let flat = if last < first { y[n - 1] } else { y[0] };
            let c = if (flat - lo).abs() < (flat - hi).abs() { lo - 0.02 * (hi - lo) } else { hi + 0.02 * (hi - lo) };
            let up = if y.iter().sum::<f64>() / n as f64 > c { 1. } else { -1. };
            let (a, b) = straight(x.iter().zip(y).map(|(x, y)| (*x, ((y - c) * up).ln())));
            vec![up * a.exp(), b, c]
        },
    },
    Model { name: "Power", formula: "a x^b", numbers: &["a", "b"], sum: false, per_x: &[0, 0], at: |p, x| p[0] * x.powf(p[1]), start: |x, y| { let (a, b) = straight(x.iter().zip(y).filter(|p| *p.0 > 0. && *p.1 > 0.).map(|(x, y)| (x.ln(), y.ln()))); vec![a.exp(), b] } },
    Model { name: "Logarithm", formula: "a + b ln x", numbers: &["a", "b"], sum: true, per_x: &[], at: |p, x| p[0] + p[1] * x.ln(), start: |x, y| { let (a, b) = straight(x.iter().zip(y).filter(|p| *p.0 > 0.).map(|(x, y)| (x.ln(), *y))); vec![a, b] } },
    Model {
        name: "Saturation",
        formula: "a (1 − e^(−b x))",
        numbers: &["a", "b"],
        sum: false,
        per_x: &[0, -1],
        at: |p, x| p[0] * (1. - (-p[1] * x).exp()),
        start: |x, y| {
            let (lo, hi) = ends(y);
            let top = if hi.abs() > lo.abs() { hi } else { lo } * 1.1;
            // It is at 63 % after 1/b.
            let at = x.iter().zip(y).filter(|p| (p.1 / top) > 0.5).map(|p| *p.0).fold(f64::INFINITY, f64::min);
            vec![top, if at.is_finite() && at > 0. { 0.8 / at } else { 1. / ends(x).1.abs().max(1e-12) }]
        },
    },
    Model {
        name: "Sine",
        formula: "a sin(2π b x + c) + d",
        numbers: &["a", "b", "c", "d"],
        sum: false,
        per_x: &[0, -1, 0, 0],
        at: |p, x| p[0] * (std::f64::consts::TAU * p[1] * x + p[2]).sin() + p[3],
        start: sine_start,
    },
    Model {
        name: "Gaussian",
        formula: "a e^(−((x − b) / c)² / 2) + d",
        numbers: &["a", "b", "c", "d"],
        sum: false,
        per_x: &[0, 1, 1, 0],
        at: |p, x| p[0] * (-((x - p[1]) / p[2]).powi(2) / 2.).exp() + p[3],
        start: |x, y| {
            let (lo, hi) = ends(y);
            let (at, _) = x.iter().zip(y).max_by(|a, b| a.1.total_cmp(b.1)).unwrap_or((&0., &0.));
            let over = x.iter().zip(y).filter(|p| *p.1 > (lo + hi) / 2.).map(|p| *p.0).collect::<Vec<_>>();
            let (a, b) = ends(&over);
            let (from, to) = ends(x);
            vec![hi - lo, *at, ((b - a) / 2.355).max((to - from) * 1e-3), lo]
        },
    },
];

#[derive(Debug, Clone, PartialEq)]
pub struct Fit {
    pub numbers: Vec<f64>,
    /// The standard error of each, and half of its 95 % confidence interval.
    pub errors: Vec<f64>,
    pub within: Vec<f64>,
    /// The part of the spread that the curve explains, from 0 to 1.
    pub explained: f64,
    /// The residual standard deviation: the root of the sum of squares over the points less the parameters.
    pub off: f64,
    /// The sum of the squares of those distances.
    pub squares: f64,
    pub points: usize,
    /// What speaks against this curve, in words.
    pub doubts: Vec<String>,
}

impl Fit {
    /// R² as a number. One that is not 1 is never rounded up to 1.
    pub fn r_squared(&self) -> String {
        let t = format!("{:.5}", self.explained);
        if t == "1.00000" && self.explained < 1. { "> 0.99999".into() } else if self.explained == 1. { "1".into() } else { t }
    }
}

impl Model {
    pub fn value(&self, p: &[f64], x: f64) -> f64 {
        (self.at)(p, x)
    }

    /// What the ± of a result means. It is an estimate, and only under these conditions.
    pub fn plus_minus(&self) -> &'static str {
        if self.sum {
            "±: 95 % confidence interval. It applies if the model describes the data and the errors are independent, normally distributed and of equal size."
        } else {
            "±: approximate 95 % confidence interval. It applies if the model describes the data and the errors are independent, normally distributed and of equal size."
        }
    }
}

/// What the curve leaves over at each point.
fn p_left(m: &Model, p: &[f64], x: &[f64], y: &[f64]) -> Vec<f64> {
    x.iter().zip(y).map(|(x, y)| y - (m.at)(p, *x)).collect()
}

/// Whether what is left over still bends: would x squared and x cubed, added to the curve, take away more than luck does (F test,
/// 1 in 100)? The runs above need 12 points and long stretches; a line through 12 points of a parabola was passed by them.
/// `j` is the slope of the curve for each number at each point. With 2 and m degrees of freedom the chance has a closed form,
/// (rest / all)^(m / 2), and with one of the two already in the curve it is on the careful side.
fn bends(j: &[Vec<f64>], left: &[f64], x: &[f64]) -> bool {
    let (n, k) = (x.len(), j.first().map_or(0, Vec::len));
    if n < 8 || n < k + 5 {
        return false;
    }
    let (low, high) = x.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| (a.min(*v), b.max(*v)));
    let unit: Vec<f64> = x.iter().map(|v| 2. * (v - low) / (high - low) - 1.).collect();
    let dot = |a: &[f64], b: &[f64]| a.iter().zip(b).map(|(a, b)| a * b).sum::<f64>();
    let columns = (0..k).map(|c| j.iter().map(|r| r[c]).collect::<Vec<_>>()).chain([2, 3].map(|e| unit.iter().map(|v| v.powi(e)).collect()));
    let mut base: Vec<Vec<f64>> = vec![];
    let (all, mut taken) = (dot(left, left), 0.);
    for (c, mut v) in columns.enumerate() {
        let size = dot(&v, &v).sqrt();
        // Twice, so that rounding leaves nothing of the others in it.
        for _ in 0..2 {
            for b in &base {
                let d = dot(&v, b);
                v.iter_mut().zip(b).for_each(|(v, b)| *v -= d * b);
            }
        }
        let rest = dot(&v, &v).sqrt();
        if !rest.is_finite() || rest <= 1e-7 * size {
            continue;
        }
        v.iter_mut().for_each(|v| *v /= rest);
        if c >= k {
            taken += dot(&v, left).powi(2);
        }
        base.push(v);
    }
    all > 0. && ((1. - taken / all).max(0.)).powf((n - k - 2) as f64 / 2.) < 0.01
}

/// Householder's way to solve a least squares problem. Gives the answer and the inverse of RᵀR, or nothing when the
/// columns say the same.
fn least(mut a: Vec<Vec<f64>>, mut b: Vec<f64>) -> Option<(Vec<f64>, Vec<Vec<f64>>)> {
    let (m, n) = (a.len(), a.first()?.len());
    if m < n {
        return None;
    }
    // Columns of very different size are brought to one size first.
    let size: Vec<f64> = (0..n).map(|j| a.iter().map(|r| r[j] * r[j]).sum::<f64>().sqrt()).collect();
    if size.iter().any(|s| !(*s > 0. && s.is_finite())) {
        return None;
    }
    a.iter_mut().for_each(|r| r.iter_mut().zip(&size).for_each(|(v, s)| *v /= s));
    for k in 0..n {
        let long = (k..m).map(|i| a[i][k] * a[i][k]).sum::<f64>().sqrt();
        if long < 1e-14 {
            return None;
        }
        let head = if a[k][k] > 0. { -long } else { long };
        let mut v: Vec<f64> = (k..m).map(|i| a[i][k]).collect();
        v[0] -= head;
        let vv: f64 = v.iter().map(|x| x * x).sum();
        for j in k..n {
            let s = 2. * (k..m).map(|i| v[i - k] * a[i][j]).sum::<f64>() / vv;
            (k..m).for_each(|i| a[i][j] -= s * v[i - k]);
        }
        let s = 2. * (k..m).map(|i| v[i - k] * b[i]).sum::<f64>() / vv;
        (k..m).for_each(|i| b[i] -= s * v[i - k]);
    }
    let back = |rhs: &[f64]| { let mut x = vec![0.; n]; for k in (0..n).rev() { x[k] = (rhs[k] - (k + 1..n).map(|j| a[k][j] * x[j]).sum::<f64>()) / a[k][k]; } x };
    let x = back(&b);
    let inverse: Vec<Vec<f64>> = (0..n).map(|j| { let mut e = vec![0.; n]; e[j] = 1.; back(&e) }).collect();
    let cov = (0..n).map(|i| (0..n).map(|j| (0..n).map(|k| inverse[k][i] * inverse[k][j]).sum::<f64>() / size[i] / size[j]).collect()).collect();
    let x: Vec<f64> = x.iter().zip(&size).map(|(x, s)| x / s).collect();
    x.iter().all(|v| v.is_finite()).then_some((x, cov))
}

/// The most frequencies, in steps of half a turn over the points, that are tried one after the other.
const TRIED: usize = 2000;

/// How much a wave of this frequency is in the points: the frequency, and its sine and cosine part.
fn wave(x: &[f64], y: &[f64], mid: f64, f: f64) -> (f64, f64, f64) {
    let (mut s, mut c) = (0., 0.);
    for (x, y) in x.iter().zip(y) {
        let t = std::f64::consts::TAU * f * x;
        s += (y - mid) * t.sin();
        c += (y - mid) * t.cos();
    }
    (f, s, c)
}

fn stronger(a: &(f64, f64, f64), b: &(f64, f64, f64)) -> std::cmp::Ordering {
    (a.1 * a.1 + a.2 * a.2).total_cmp(&(b.1 * b.1 + b.2 * b.2))
}

/// Where the fit of a sine begins: the frequency that explains most. Up to 4000 points every frequency that they can show is
/// tried. Of more points that would only be the slow ones, so the fast ones are looked for in the first 4000, and the best of them
/// is made finer as more points are taken: twice the points tell frequencies apart that are twice as close.
fn sine_start(x: &[f64], y: &[f64]) -> Vec<f64> {
    let (lo, hi) = ends(y);
    let mid = y.iter().sum::<f64>() / y.len() as f64;
    let span = |n: usize| { let (from, to) = ends(&x[..n]); (to - from).max(1e-300) };
    let search = |n: usize| {
        let (most, wide) = ((n / 2).clamp(4, TRIED), span(n));
        (1..most * 2).map(|k| wave(&x[..n], &y[..n], mid, k as f64 / 2. / wide)).max_by(stronger).unwrap_or((1. / wide, 1., 0.))
    };
    let mut best = search(x.len());
    if x.len() > 2 * TRIED {
        let mut n = 2 * TRIED;
        let mut fast = search(n);
        while n < x.len() {
            // Half of the last step to each side, in steps of a quarter turn over the points that are taken now.
            let last = 0.5 / span(n);
            n = (2 * n).min(x.len());
            let step = 0.25 / span(n);
            let to = (last / step).ceil().min(64.) as i32;
            fast = (-to..=to).map(|k| wave(&x[..n], &y[..n], mid, fast.0 + f64::from(k) * step)).filter(|w| w.0 > 0.).max_by(stronger).unwrap_or(fast);
        }
        if stronger(&fast, &best).is_gt() {
            best = fast;
        }
    }
    vec![(hi - lo) / 2., best.0, best.2.atan2(best.1), mid]
}

/// How many standard errors hold 95 % with few points: Student's t. Up to 10 degrees of freedom from the table, and beyond by
/// Cornish and Fisher's series, which is off by less than 1 in 10 000 there. At 3 it gave 3.159 for 3.182.
pub fn t95(free: f64) -> f64 {
    const FEW: [f64; 10] = [12.706_205, 4.302_653, 3.182_446, 2.776_445, 2.570_582, 2.446_912, 2.364_624, 2.306_004, 2.262_157, 2.228_139];
    let z: f64 = 1.959_963_985;
    if free < 11. {
        return FEW[(free as usize).clamp(1, 10) - 1];
    }
    let (z3, z5, z7) = (z.powi(3), z.powi(5), z.powi(7));
    z + (z3 + z) / (4. * free) + (5. * z5 + 16. * z3 + 3. * z) / (96. * free * free) + (3. * z7 + 19. * z5 + 17. * z3 - 15. * z) / (384. * free.powi(3))
}

/// Finds the numbers of a curve that come nearest to the points (Levenberg and Marquardt). `from` is another place to
/// begin, when the one the model finds leads nowhere.
pub fn fit(m: &Model, x: &[f64], y: &[f64], from: Option<&[f64]>) -> Result<Fit, String> {
    let (x, y): (Vec<f64>, Vec<f64>) = x.iter().zip(y).filter(|(a, b)| a.is_finite() && b.is_finite()).map(|(a, b)| (*a, *b)).unzip();
    let (n, k) = (x.len(), m.numbers.len());
    if n <= k {
        return Err(format!("{} needs more than {k} points. The data has {n}", m.name));
    }
    let wide = { let (a, b) = ends(&x); b - a };
    if !(wide > 0.) {
        return Err("all points have the same x value".into());
    }
    let mut p = from.map_or_else(|| (m.start)(&x, &y), <[f64]>::to_vec);
    p.iter_mut().filter(|v| !v.is_finite()).for_each(|v| *v = 1.);
    let sum = |p: &[f64]| x.iter().zip(&y).map(|(x, y)| (y - (m.at)(p, *x)).powi(2)).sum::<f64>();
    // Not 0, as not all x are the same.
    let far = x.iter().fold(0f64, |m, v| m.max(v.abs()));
    let slopes = |p: &[f64]| -> Vec<Vec<f64>> {
        if m.sum {
            return x.iter().map(|x| (0..k).map(|j| { let mut one = vec![0.; k]; one[j] = 1.; (m.at)(&one, *x) }).collect()).collect();
        }
        // The least step is in the unit of the number. A plain 6e-9 was 30 times a rate of 2e-10 per ns, and wider than a pulse of 2 ns
        // in seconds: the search stopped early, at a wrong number with an error near 0.
        let h: Vec<f64> = p.iter().zip(m.per_x).map(|(v, e)| (v.abs() * 6e-6).max(6e-9 * far.powi(*e))).collect();
        x.iter().map(|x| (0..k).map(|j| { let (mut a, mut b) = (p.to_vec(), p.to_vec()); a[j] -= h[j]; b[j] += h[j]; ((m.at)(&b, *x) - (m.at)(&a, *x)) / (b[j] - a[j]) }).collect()).collect()
    };
    let mut now = sum(&p);
    if !now.is_finite() {
        return Err(format!("{} cannot be fitted to this data. The formula has no value at some points", m.name));
    }
    let mut damp = 1e-3;
    for _ in 0..400 {
        let j = slopes(&p);
        let r: Vec<f64> = x.iter().zip(&y).map(|(x, y)| y - (m.at)(&p, *x)).collect();
        let size: Vec<f64> = (0..k).map(|c| j.iter().map(|r| r[c] * r[c]).sum::<f64>().sqrt().max(1e-300)).collect();
        let mut better = false;
        let mut small = false;
        for _ in 0..30 {
            // The damping stands as more rows below.
            let mut a = j.clone();
            a.extend((0..k).map(|c| (0..k).map(|d| if c == d { f64::sqrt(damp) * size[c] } else { 0. }).collect::<Vec<_>>()));
            let mut b = r.clone();
            b.extend(vec![0.; k]);
            let Some((step, _)) = least(a, b) else { damp *= 10.; continue };
            let q: Vec<f64> = p.iter().zip(&step).map(|(a, b)| a + b).collect();
            let then = sum(&q);
            small = step.iter().zip(&p).all(|(s, v)| s.abs() <= 1e-13 * (v.abs() + 1e-13));
            if then.is_finite() && then <= now {
                let gain = now - then;
                (p, better) = (q, gain > 1e-15 * now);
                now = then;
                damp = (damp / 8.).max(1e-20);
                break;
            }
            if small { break }
            damp = (damp * 8.).min(1e20);
        }
        if !better || small {
            break;
        }
    }
    let j = slopes(&p);
    let free = (n - k) as f64;
    let off = (now / free).sqrt();
    let (_, cov) = least(j.clone(), vec![0.; n]).ok_or_else(|| format!("{} cannot be fitted to this data. Two of its parameters have the same effect", m.name))?;
    let errors: Vec<f64> = (0..k).map(|i| off * cov[i][i].max(0.).sqrt()).collect();
    let mean = y.iter().sum::<f64>() / n as f64;
    let all: f64 = y.iter().map(|v| (v - mean).powi(2)).sum();
    let explained = if all > 0. { 1. - now / all } else { 1. };
    let within: Vec<f64> = errors.iter().map(|e| e * t95(free)).collect();
    let bent = bends(&j, &p_left(m, &p, &x[..], &y[..]), &x[..]) && off > 1e-9 * (all / n as f64).sqrt();
    let mut doubts = vec![];
    // Distances of a curve of the right kind change their side as a coin does. Long runs on one side say that the
    // curve bends where it should not (Wald and Wolfowitz).
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|a, b| x[*a].total_cmp(&x[*b]));
    let sides: Vec<bool> = order.iter().map(|i| y[*i] - (m.at)(&p, x[*i])).filter(|r| r.abs() > 1e-12 * off.max(1e-300)).map(|r| r > 0.).collect();
    let (up, down) = (sides.iter().filter(|s| **s).count() as f64, sides.iter().filter(|s| !**s).count() as f64);
    let mut stretches = bent;
    if up + down >= 12. && up > 0. && down > 0. && off > 1e-9 * (all / n as f64).sqrt() {
        let runs = 1. + sides.windows(2).filter(|w| w[0] != w[1]).count() as f64;
        let t = up + down;
        let (usual, spread) = (2. * up * down / t + 1., (2. * up * down * (2. * up * down - t) / (t * t * (t - 1.))).sqrt());
        stretches |= runs < usual - 2.6 * spread;
    }
    if stretches {
        doubts.push("The residuals keep one sign over long stretches. Either this model does not describe the data, or the points are not independent.".into());
    }
    m.numbers.iter().zip(p.iter().zip(&within)).filter(|(_, (v, w))| w.abs() > v.abs()).for_each(|(name, _)| doubts.push(format!("{name} is not significantly different from zero: its confidence interval includes zero.")));
    if explained < 0.5 {
        doubts.push(format!("R² is only {:.2}. The model explains less than half of the variation.", explained.max(0.)));
    }
    Ok(Fit { numbers: p, errors, within, explained, off, squares: now, points: n, doubts })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// NIST's reference datasets for statistical programs: the numbers it certifies, and the points, from its files.
    fn nist(text: &str) -> (Vec<f64>, Vec<f64>) {
        let at = text.lines().position(|l| l.starts_with("Data:") && l.split_whitespace().nth(1) == Some("y")).unwrap();
        text.lines().skip(at + 1).filter_map(|l| { let v: Vec<f64> = l.split_whitespace().filter_map(|w| w.parse().ok()).collect(); (v.len() == 2).then(|| (v[1], v[0])) }).unzip()
    }

    fn model(name: &str) -> &'static Model {
        MODELS.iter().find(|m| m.name == name).unwrap()
    }

    fn near(a: f64, b: f64, digits: i32) {
        assert!((a - b).abs() <= b.abs() * 10f64.powi(-digits), "{a} and NIST certifies {b}");
    }

    #[test]
    fn straight_and_bent_lines_agree_with_nist() {
        let (x, y) = nist(include_str!("../tests/nist/Norris.dat"));
        let f = fit(model("Line"), &x, &y, None).unwrap();
        near(f.numbers[0], -0.262323073774029, 9);
        near(f.numbers[1], 1.00211681802045, 11);
        near(f.errors[0], 0.232818234301152, 7);
        near(f.errors[1], 0.429796848199937e-3, 7);
        near(f.off, 0.884796396144373, 9);
        near(f.explained, 0.999993745883712, 11);
        let (x, y) = nist(include_str!("../tests/nist/Pontius.dat"));
        let f = fit(model("Parabola"), &x, &y, None).unwrap();
        near(f.numbers[0], 0.673565789473684e-3, 5);
        near(f.numbers[1], 0.732059160401003e-6, 8);
        near(f.numbers[2], -0.316081871345029e-14, 5);
        near(f.off, 0.205177424076185e-3, 5);
    }

    #[test]
    fn curves_agree_with_nist() {
        let (x, y) = nist(include_str!("../tests/nist/Misra1a.dat"));
        let f = fit(model("Saturation"), &x, &y, None).unwrap();
        near(f.numbers[0], 2.3894212918e2, 7);
        near(f.numbers[1], 5.5015643181e-4, 7);
        near(f.errors[0], 2.7070075241, 5);
        near(f.errors[1], 7.2668688436e-6, 5);
        near(f.squares, 1.2455138894e-1, 8);
        let (x, y) = nist(include_str!("../tests/nist/BoxBOD.dat"));
        let f = fit(model("Saturation"), &x, &y, None).unwrap();
        near(f.numbers[0], 2.1380940889e2, 6);
        near(f.numbers[1], 5.4723748542e-1, 6);
        near(f.off, 1.7088072423e1, 8);
        let (x, y) = nist(include_str!("../tests/nist/DanWood.dat"));
        let f = fit(model("Power"), &x, &y, None).unwrap();
        near(f.numbers[0], 7.6886226176e-1, 7);
        near(f.numbers[1], 3.8604055871, 7);
        near(f.errors[0], 1.8281973860e-2, 5);
        near(f.squares, 4.3173084083e-3, 8);
    }

    #[test]
    fn r_squared_is_a_number_and_not_rounded_up_to_one() {
        let of = |explained: f64| Fit { numbers: vec![], errors: vec![], within: vec![], explained, off: 0., squares: 0., points: 0, doubts: vec![] }.r_squared();
        assert_eq!([of(0.999853), of(0.9999999), of(1.), of(0.4)], ["0.99985", "> 0.99999", "1", "0.40000"]);
        // The interval of a curve that is no sum of its parameters is only approximate, and says so.
        assert!(model("Line").plus_minus().starts_with("±: 95 % confidence interval") && model("Exponential").plus_minus().contains("approximate 95 %"));
    }

    #[test]
    fn the_wrong_curve_is_doubted() {
        let x: Vec<f64> = (0..100).map(|i| f64::from(i) * 0.1).collect();
        // A little noise that comes out the same each time.
        let noise = |i: usize| (((i * 7919 + 13) % 101) as f64 / 101. - 0.5) * 0.2;
        let y: Vec<f64> = x.iter().enumerate().map(|(i, x)| 0.3 * x * x + noise(i)).collect();
        let f = fit(model("Line"), &x, &y, None).unwrap();
        assert!(f.doubts.iter().any(|d| d.contains("does not describe the data")), "{f:?}");
        let f = fit(model("Parabola"), &x, &y, None).unwrap();
        assert!(!f.doubts.iter().any(|d| d.contains("does not describe the data")) && (f.numbers[2] - 0.3).abs() < 0.01, "{f:?}");
        let y: Vec<f64> = x.iter().enumerate().map(|(i, x)| 2. * (std::f64::consts::TAU * 0.7 * x + 0.4).sin() + 5. + noise(i)).collect();
        let f = fit(model("Sine"), &x, &y, None).unwrap();
        assert!((f.numbers[1].abs() - 0.7).abs() < 1e-3 && (f.numbers[3] - 5.).abs() < 0.02, "{f:?}");
        let y: Vec<f64> = x.iter().map(|x| 3. * (-((x - 4.) / 0.8).powi(2) / 2.).exp() + 1.).collect();
        let f = fit(model("Gaussian"), &x, &y, None).unwrap();
        assert!((f.numbers[1] - 4.).abs() < 1e-6 && (f.numbers[2].abs() - 0.8).abs() < 1e-6, "{f:?}");
        let y: Vec<f64> = x.iter().map(|x| 10. - 8. * (-0.5 * x).exp()).collect();
        let f = fit(model("Exponential"), &x, &y, None).unwrap();
        assert!((f.numbers[1] + 0.5).abs() < 1e-6 && (f.numbers[2] - 10.).abs() < 1e-5, "{f:?}");
        assert!(fit(model("Cubic"), &x[..4], &y[..4], None).is_err());
        assert!(fit(model("Line"), &[1., 1., 1.], &[1., 2., 3.], None).is_err());
    }

    /// The closed form of Student's distribution with 3 degrees of freedom: 1/2 + (x / (1 + x²) + atan x) / π with x = t / √3. 95 %
    /// lie within t, so 97.5 % lie below it. With 1 degree it is tan(0.475 π). With 11 the tables say 2.200985.
    #[test]
    fn the_95_percent_of_few_points_are_those_of_student() {
        let x = t95(3.) / 3f64.sqrt();
        assert!((0.5 + (x / (1. + x * x) + x.atan()) / std::f64::consts::PI - 0.975).abs() < 1e-7);
        assert!((t95(1.) - (0.475 * std::f64::consts::PI).tan()).abs() < 1e-5);
        assert!((t95(11.) - 2.200_985).abs() < 2e-4, "{}", t95(11.));
        assert!((1..200).all(|n| t95(f64::from(n)) > t95(f64::from(n + 1))), "more points, a narrower interval");
    }

    /// The same points with x in another unit give the same curve and the same errors, from nanoseconds in seconds to seconds in
    /// nanoseconds. The numbers that the points are made from lie within five standard errors.
    #[test]
    fn a_curve_does_not_depend_on_the_unit_of_x() {
        const NOISE: [f64; 6] = [0.02, -0.01, 0.03, -0.03, 0.01, -0.02];
        let made: [(&str, &[f64]); 4] = [("Exponential", &[10., -0.2, 2.]), ("Saturation", &[5., 0.2]), ("Sine", &[2., 0.13, 0.4, 5.]), ("Gaussian", &[5., 10.3, 2.2, 1.])];
        for (name, truth) in made {
            let m = model(name);
            let x: Vec<f64> = (1..=24).map(f64::from).collect();
            let y: Vec<f64> = x.iter().enumerate().map(|(i, x)| ((m.value(truth, *x) + NOISE[i * i % 6]) * 1000.).round() / 1000.).collect();
            let plain = fit(m, &x, &y, None).unwrap();
            for (i, t) in truth.iter().enumerate() {
                assert!((plain.numbers[i] - t).abs() < 5. * plain.errors[i], "{name}: {plain:?}");
            }
            for unit in [1e-12, 1e-9, 1e3, 1e9] {
                let scaled: Vec<f64> = x.iter().map(|x| x * unit).collect();
                let f = fit(m, &scaled, &y, None).unwrap_or_else(|e| panic!("{name}, {unit}: {e}"));
                near(f.off, plain.off, 6);
                for (i, e) in m.per_x.iter().enumerate() {
                    near(f.numbers[i] / unit.powi(*e), plain.numbers[i], 6);
                    near(f.errors[i] / unit.powi(*e), plain.errors[i], 5);
                }
            }
        }
    }

    /// 2 s at 10 kHz of a 1300 Hz tone, far below half the rate. Only frequencies up to 1000 Hz were tried, so the fit began, and
    /// ended, at a false one. A slow wave over the same points is found as before.
    #[test]
    fn a_fast_sine_in_a_long_recording_is_found() {
        let x: Vec<f64> = (0..20_000).map(|i| f64::from(i) / 10_000.).collect();
        for tone in [1300., 4321.7, 0.8] {
            let y: Vec<f64> = x.iter().map(|x| 2. * (std::f64::consts::TAU * tone * x + 0.4).sin() + 5.).collect();
            let f = fit(MODELS.iter().find(|m| m.name == "Sine").unwrap(), &x, &y, None).unwrap();
            assert!((f.numbers[1].abs() - tone).abs() < 1e-6 && (f.numbers[0].abs() - 2.).abs() < 1e-6, "{tone}: {f:?}");
        }
    }
}
