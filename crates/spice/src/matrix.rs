//! Solves the circuit equations. Small circuits use a dense matrix, large ones a sparse one.

use crate::num::Scalar;

/// Above this many unknowns the sparse solver wins.
const DENSE_LIMIT: usize = 48;

pub(crate) struct Matrix<T> {
    n: usize,
    store: Store<T>,
}

enum Store<T> {
    Dense(Vec<T>),
    Sparse(Sparse<T>),
}

struct Sparse<T> {
    rows: Vec<Vec<(usize, T)>>,
    /// The pivot order of the last solve: (row, column). Reused while it stays safe.
    order: Vec<(usize, usize)>,
}

/// The equations have no single answer. `unknown` is the column that could not be solved.
#[derive(Debug, PartialEq)]
pub(crate) struct Singular {
    pub unknown: usize,
}

impl<T: Scalar> Matrix<T> {
    pub fn new(n: usize) -> Self {
        Self::with_limit(n, DENSE_LIMIT)
    }

    fn with_limit(n: usize, dense_limit: usize) -> Self {
        let store = if n <= dense_limit {
            Store::Dense(vec![T::default(); n * n])
        } else {
            Store::Sparse(Sparse { rows: vec![Vec::new(); n], order: Vec::new() })
        };
        Matrix { n, store }
    }

    pub fn clear(&mut self) {
        match &mut self.store {
            Store::Dense(a) => a.fill(T::default()),
            // Keep the places, so the next fill does not allocate.
            Store::Sparse(s) => s.rows.iter_mut().flatten().for_each(|e| e.1 = T::default()),
        }
    }

    pub fn add(&mut self, r: usize, c: usize, v: T) {
        match &mut self.store {
            Store::Dense(a) => a[r * self.n + c] = a[r * self.n + c] + v,
            Store::Sparse(s) => match s.rows[r].iter_mut().find(|e| e.0 == c) {
                Some(e) => e.1 = e.1 + v,
                None => s.rows[r].push((c, v)),
            },
        }
    }

    /// The same matrix with rows and columns swapped. Noise needs it.
    // Kept although only the test `complex_and_transposed` calls it: noise is worked out in `device` and not asked
    // for yet, and it will need this.
    #[allow(dead_code)]
    pub fn transposed(&self) -> Self {
        let mut t = Self::new(self.n);
        self.each(|r, c, v| t.add(c, r, v));
        t
    }

    pub fn each(&self, mut f: impl FnMut(usize, usize, T)) {
        match &self.store {
            Store::Dense(a) => {
                for (i, v) in a.iter().enumerate() {
                    if v.size() != 0.0 {
                        f(i / self.n, i % self.n, *v);
                    }
                }
            }
            Store::Sparse(s) => {
                for (r, row) in s.rows.iter().enumerate() {
                    for &(c, v) in row {
                        f(r, c, v);
                    }
                }
            }
        }
    }

    /// Solves for `b` in place. The dense matrix is used up by this: clear and fill it again.
    pub fn solve(&mut self, b: &mut [T]) -> Result<(), Singular> {
        let n = self.n;
        match &mut self.store {
            Store::Dense(a) => dense(a, n, b),
            Store::Sparse(s) => s.solve(b),
        }
    }
}

fn dense<T: Scalar>(a: &mut [T], n: usize, b: &mut [T]) -> Result<(), Singular> {
    for k in 0..n {
        let (mut best, mut at) = (0.0, k);
        for r in k..n {
            let m = a[r * n + k].size();
            if m > best {
                (best, at) = (m, r);
            }
        }
        if !best.is_finite() || best < 1e-40 {
            return Err(Singular { unknown: k });
        }
        if at != k {
            for c in k..n {
                a.swap(k * n + c, at * n + c);
            }
            b.swap(k, at);
        }
        let (top, low) = a.split_at_mut((k + 1) * n);
        let pivot = &top[k * n..];
        for (i, row) in low.chunks_exact_mut(n).enumerate() {
            if row[k].size() == 0.0 {
                continue;
            }
            let f = row[k] / pivot[k];
            for c in k + 1..n {
                row[c] = row[c] - f * pivot[c];
            }
            b[k + 1 + i] = b[k + 1 + i] - f * b[k];
        }
    }
    for k in (0..n).rev() {
        let mut v = b[k];
        for c in k + 1..n {
            v = v - a[k * n + c] * b[c];
        }
        b[k] = v / a[k * n + k];
    }
    Ok(())
}

impl<T: Scalar> Sparse<T> {
    fn solve(&mut self, b: &mut [T]) -> Result<(), Singular> {
        if !self.order.is_empty() {
            let order = std::mem::take(&mut self.order);
            let mut x = b.to_vec();
            if self.factor(&mut x, Some(&order)).is_ok() {
                self.order = order;
                b.copy_from_slice(&x);
                return Ok(());
            }
        }
        self.order = self.factor(b, None)?;
        Ok(())
    }

    /// Gaussian elimination that picks pivots with few neighbours (Markowitz), so little fills in.
    /// A pivot must be at least a thousandth of the largest entry in its row.
    fn factor(&self, b: &mut [T], order: Option<&[(usize, usize)]>) -> Result<Vec<(usize, usize)>, Singular> {
        let n = self.rows.len();
        let mut rows: Vec<Vec<(usize, T)>> =
            self.rows.iter().map(|r| r.iter().copied().filter(|e| e.1.size() != 0.0).collect()).collect();
        let mut cols: Vec<Vec<usize>> = vec![Vec::new(); n];
        for (r, row) in rows.iter().enumerate() {
            for e in row {
                cols[e.0].push(r);
            }
        }
        let mut done = vec![false; n];
        // Where each column sits in the row being changed, plus one. Zero is "not there".
        let mut place = vec![0usize; n];
        let mut picked = Vec::with_capacity(n);
        for k in 0..n {
            let (pr, pc) = match order {
                Some(o) => o[k],
                None => Self::pick(&rows, &cols, &done)?,
            };
            let largest = rows[pr].iter().map(|e| e.1.size()).fold(0.0, f64::max);
            let Some(pivot) = rows[pr].iter().find(|e| e.0 == pc).map(|e| e.1) else {
                return Err(Singular { unknown: pc });
            };
            if !largest.is_finite() || pivot.size() < 1e-40 || pivot.size() < largest * 1e-3 {
                return Err(Singular { unknown: pc });
            }
            done[pr] = true;
            picked.push((pr, pc));
            let prow = std::mem::take(&mut rows[pr]);
            for e in &prow {
                cols[e.0].retain(|&r| r != pr);
            }
            let targets = std::mem::take(&mut cols[pc]);
            for r in targets {
                let row = &mut rows[r];
                for (i, e) in row.iter().enumerate() {
                    place[e.0] = i + 1;
                }
                let f = row[place[pc] - 1].1 / pivot;
                for &(c, v) in &prow {
                    if c == pc {
                        continue;
                    }
                    if place[c] > 0 {
                        let e = &mut row[place[c] - 1];
                        e.1 = e.1 - f * v;
                    } else {
                        row.push((c, T::default() - f * v));
                        cols[c].push(r);
                    }
                }
                for e in row.iter() {
                    place[e.0] = 0;
                }
                row.retain(|e| e.0 != pc);
                b[r] = b[r] - f * b[pr];
            }
            rows[pr] = prow;
        }
        let mut x = vec![T::default(); n];
        for &(r, c) in picked.iter().rev() {
            let mut v = b[r];
            let mut p = T::from_real(1.0);
            for e in &rows[r] {
                if e.0 == c {
                    p = e.1;
                } else {
                    v = v - e.1 * x[e.0];
                }
            }
            x[c] = v / p;
        }
        b.copy_from_slice(&x);
        Ok(picked)
    }

    fn pick(rows: &[Vec<(usize, T)>], cols: &[Vec<usize>], done: &[bool]) -> Result<(usize, usize), Singular> {
        let mut best = (usize::MAX, 0.0, 0, 0);
        for (r, row) in rows.iter().enumerate() {
            if done[r] || (best.0 != usize::MAX && row.len().saturating_sub(1) > best.0) {
                continue;
            }
            let largest = row.iter().map(|e| e.1.size()).fold(0.0, f64::max);
            if largest < 1e-40 || !largest.is_finite() {
                // This row says nothing. Name a column nobody else can solve, if there is one.
                let unknown = row.first().map_or_else(
                    || cols.iter().position(|c| c.is_empty()).unwrap_or(r),
                    |e| e.0,
                );
                return Err(Singular { unknown });
            }
            for &(c, v) in row {
                let m = v.size();
                if m < largest * 1e-3 {
                    continue;
                }
                let cost = (row.len() - 1) * (cols[c].len() - 1);
                if cost < best.0 || (cost == best.0 && m > best.1) {
                    best = (cost, m, r, c);
                }
            }
        }
        if best.0 == usize::MAX { Err(Singular { unknown: 0 }) } else { Ok((best.2, best.3)) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::num::C64;

    /// A ladder of resistors with a fixed first node and a voltage source row, which has a zero diagonal.
    fn ladder(m: &mut Matrix<f64>, n: usize, g: f64) {
        for i in 0..n - 2 {
            m.add(i, i, g);
            m.add(i + 1, i + 1, g);
            m.add(i, i + 1, -g);
            m.add(i + 1, i, -g);
        }
        m.add(n - 2, n - 2, g);
        m.add(0, n - 1, 1.0);
        m.add(n - 1, 0, 1.0);
    }

    #[test]
    fn sparse_and_dense_agree_with_theory() {
        for limit in [0, 1000] {
            let n = 102;
            let mut m = Matrix::with_limit(n, limit);
            for pass in 1..4 {
                let g = pass as f64;
                m.clear();
                ladder(&mut m, n, g);
                let mut b = vec![0.0; n];
                b[n - 1] = 101.0;
                m.solve(&mut b).unwrap();
                // 101 equal resistors from 101 V to ground: one volt each.
                for (i, v) in b[..n - 1].iter().enumerate() {
                    assert!((v - (101.0 - i as f64)).abs() < 1e-9, "node {i}: {v}");
                }
                assert!((b[n - 1] + g).abs() < 1e-9);
            }
        }
    }

    #[test]
    fn singular_names_the_unknown() {
        for limit in [0, 10] {
            let mut m = Matrix::with_limit(3, limit);
            m.add(0, 0, 1.0);
            m.add(1, 1, 1.0);
            assert_eq!(m.solve(&mut [1.0, 1.0, 0.0]), Err(Singular { unknown: 2 }));
        }
    }

    #[test]
    fn complex_and_transposed() {
        let j = C64::new(0.0, 1.0);
        let one = C64::real(1.0);
        for limit in [0, 10] {
            let mut m = Matrix::with_limit(2, limit);
            m.add(0, 0, one);
            m.add(0, 1, j);
            m.add(1, 1, one + one);
            let mut t = m.transposed();
            let mut b = [one, one + one];
            m.solve(&mut b).unwrap();
            assert_eq!(b, [one - j, one]);
            let mut b = [one, j];
            t.solve(&mut b).unwrap();
            assert_eq!(b, [one, C64::default()]);
        }
    }

    /// Random networks: both solvers give an answer that fits the equations, also when the values change but the
    /// order of the pivots is used again.
    #[test]
    fn random_networks_fit_their_equations() {
        let mut seed = 7u64;
        let mut r = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 11) as f64 / (1u64 << 53) as f64
        };
        for round in 0..60 {
            let n = 4 + round;
            let links: Vec<(usize, usize)> =
                (0..3 * n).map(|_| ((r() * n as f64) as usize, (r() * n as f64) as usize)).collect();
            let sources = 1 + round % 3;
            for limit in [0, 1000] {
                let mut m = Matrix::with_limit(n + sources, limit);
                for _ in 0..3 {
                    m.clear();
                    let mut all = Vec::new();
                    for i in 0..n {
                        all.push((i, i, 10f64.powf(-9.0 * r())));
                    }
                    for &(a, b) in links.iter().filter(|(a, b)| a != b) {
                        let g = 10f64.powf(3.0 - 12.0 * r());
                        all.extend([(a, a, g), (b, b, g), (a, b, -g), (b, a, -g)]);
                    }
                    for s in 0..sources {
                        all.extend([(s, n + s, 1.0), (n + s, s, 1.0)]);
                    }
                    all.iter().for_each(|&(a, b, v)| m.add(a, b, v));
                    let b: Vec<f64> = (0..n + sources).map(|i| if i < n { 0.0 } else { 10.0 * r() }).collect();
                    let mut x = b.clone();
                    m.solve(&mut x).unwrap();
                    let (mut left, mut size) = (b.clone(), b.iter().map(|v| v.abs()).collect::<Vec<_>>());
                    for &(a, c, v) in &all {
                        left[a] -= v * x[c];
                        size[a] += (v * x[c]).abs();
                    }
                    for i in 0..n + sources {
                        assert!(left[i].abs() <= 1e-9 * size[i] + 1e-15, "round {round} row {i}: {} of {}", left[i], size[i]);
                    }
                }
            }
        }
    }
}
