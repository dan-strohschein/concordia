//! A sparse symmetric matrix and a sequential Jacobi-preconditioned conjugate-gradient solve in `f64`.

/// A square sparse matrix in compressed-row form.
#[derive(Debug, Clone)]
pub(crate) struct Csr {
    row_start: Vec<usize>,
    cols: Vec<u32>,
    vals: Vec<f64>,
}

/// How a solve ended.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct CgReport {
    /// Iterations run.
    pub iterations: u32,
    /// Whether the relative residual reached the tolerance.
    pub converged: bool,
}

impl Csr {
    /// Builds an `n × n` matrix, summing duplicate `(row, col)` entries in their given order.
    #[cfg(test)]
    pub(crate) fn from_triplets(n: usize, mut triplets: Vec<(u32, u32, f64)>) -> Self {
        debug_assert!(
            triplets
                .iter()
                .all(|t| (t.0 as usize) < n && (t.1 as usize) < n)
        );
        triplets.sort_by_key(|t| (t.0, t.1)); // stable: duplicates keep insertion order
        let mut row_start = vec![0usize; n + 1];
        let mut cols = Vec::new();
        let mut vals: Vec<f64> = Vec::new();
        let mut last: Option<(u32, u32)> = None;
        for (r, c, v) in triplets {
            if last == Some((r, c)) {
                *vals.last_mut().expect("a previous entry exists") += v;
            } else {
                cols.push(c);
                vals.push(v);
                row_start[r as usize + 1] = cols.len();
                last = Some((r, c));
            }
        }
        for r in 0..n {
            row_start[r + 1] = row_start[r + 1].max(row_start[r]);
        }
        Self {
            row_start,
            cols,
            vals,
        }
    }

    /// A matrix of `-0.0` (the additive identity) entries at `cols`, row `r` spanning `row_start[r]..row_start[r + 1]`.
    pub(crate) fn zeros(row_start: Vec<usize>, cols: Vec<u32>) -> Self {
        debug_assert!(row_start.first() == Some(&0) && row_start.last() == Some(&cols.len()));
        debug_assert!(row_start.windows(2).all(|w| w[0] <= w[1]));
        let vals = vec![-0.0; cols.len()];
        Self {
            row_start,
            cols,
            vals,
        }
    }

    /// Where column `c` sits within row `r`'s entries, if stored.
    pub(crate) fn offset(&self, r: usize, c: u32) -> Option<usize> {
        self.row(r).0.binary_search(&c).ok()
    }

    /// Adds `v` to row `r`'s entry at `offset` (from [`Csr::offset`]).
    pub(crate) fn add_at(&mut self, r: usize, offset: usize, v: f64) {
        debug_assert!(self.row_start[r] + offset < self.row_start[r + 1]);
        self.vals[self.row_start[r] + offset] += v;
    }

    /// Row `r`'s column indices (ascending) and values.
    pub(crate) fn row(&self, r: usize) -> (&[u32], &[f64]) {
        let span = self.row_start[r]..self.row_start[r + 1];
        (&self.cols[span.clone()], &self.vals[span])
    }

    /// Stored entries.
    pub(crate) fn entries(&self) -> usize {
        self.vals.len()
    }

    /// Number of rows.
    pub(crate) fn rows(&self) -> usize {
        self.row_start.len() - 1
    }

    /// `y = A x`.
    pub(crate) fn mul(&self, x: &[f64], y: &mut [f64]) {
        for (r, out) in y.iter_mut().enumerate() {
            let mut sum = 0.0;
            for k in self.row_start[r]..self.row_start[r + 1] {
                sum += self.vals[k] * x[self.cols[k] as usize];
            }
            *out = sum;
        }
    }

    /// The diagonal entries.
    pub(crate) fn diagonal(&self) -> Vec<f64> {
        (0..self.rows())
            .map(|r| {
                (self.row_start[r]..self.row_start[r + 1])
                    .find(|&k| self.cols[k] as usize == r)
                    .map_or(0.0, |k| self.vals[k])
            })
            .collect()
    }
}

/// Sequential dot product in index order.
fn dot(a: &[f64], b: &[f64]) -> f64 {
    let mut sum = 0.0;
    for i in 0..a.len() {
        sum += a[i] * b[i];
    }
    sum
}

/// Solves `A x = b` for symmetric positive (semi-)definite `A`, starting from `x`.
pub(crate) fn conjugate_gradient(
    a: &Csr,
    b: &[f64],
    x: &mut [f64],
    tolerance: f64,
    max_iterations: u32,
) -> CgReport {
    debug_assert!(b.len() == a.rows() && x.len() == a.rows());
    let n = a.rows();
    let inverse_diagonal: Vec<f64> = a
        .diagonal()
        .iter()
        .map(|&d| if d > 0.0 { 1.0 / d } else { 1.0 })
        .collect();
    let mut r = vec![0.0; n];
    a.mul(x, &mut r);
    for i in 0..n {
        r[i] = b[i] - r[i];
    }
    let goal = tolerance * tolerance * dot(b, b).max(f64::MIN_POSITIVE);
    let mut z: Vec<f64> = (0..n).map(|i| r[i] * inverse_diagonal[i]).collect();
    let mut p = z.clone();
    let mut rz = dot(&r, &z);
    let mut ap = vec![0.0; n];
    for iteration in 0..max_iterations {
        if dot(&r, &r) <= goal {
            return CgReport {
                iterations: iteration,
                converged: true,
            };
        }
        a.mul(&p, &mut ap);
        let pap = dot(&p, &ap);
        if pap.is_nan() || pap <= 0.0 {
            return CgReport {
                iterations: iteration,
                converged: false,
            };
        }
        let alpha = rz / pap;
        for i in 0..n {
            x[i] += alpha * p[i];
            r[i] -= alpha * ap[i];
            z[i] = r[i] * inverse_diagonal[i];
        }
        let rz_next = dot(&r, &z);
        let beta = rz_next / rz;
        rz = rz_next;
        for i in 0..n {
            p[i] = z[i] + beta * p[i];
        }
    }
    CgReport {
        iterations: max_iterations,
        converged: dot(&r, &r) <= goal,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tridiagonal(n: usize) -> Csr {
        let mut t = Vec::new();
        for i in 0..n as u32 {
            t.push((i, i, 2.0));
            if i > 0 {
                t.push((i, i - 1, -1.0));
                t.push((i - 1, i, -1.0));
            }
        }
        // A duplicate entry that must be summed.
        t.push((0, 0, 1.0));
        Csr::from_triplets(n, t)
    }

    #[test]
    fn triplets_sum_duplicates() {
        let a = tridiagonal(3);
        assert_eq!(a.diagonal(), vec![3.0, 2.0, 2.0]);
        let mut y = vec![0.0; 3];
        a.mul(&[1.0, 1.0, 1.0], &mut y);
        assert_eq!(y, vec![2.0, 0.0, 1.0]);
    }

    #[test]
    fn zeros_sum_added_values_like_triplets() {
        let cases = [
            vec![-0.0],
            vec![0.0],
            vec![-0.0, -0.0],
            vec![1e-300, 3.0, -3.0],
            vec![],
        ];
        for values in cases {
            let mut a = Csr::zeros(vec![0, 1, 1], vec![1]);
            let at = a.offset(0, 1).unwrap();
            assert_eq!(a.offset(0, 0), None);
            for &v in &values {
                a.add_at(0, at, v);
            }
            let triplets = values.iter().map(|&v| (0, 1, v)).collect();
            let b = Csr::from_triplets(2, triplets);
            let want = b.row(0).1.first().copied().unwrap_or(-0.0);
            assert_eq!(a.row(0).1[0].to_bits(), want.to_bits(), "{values:?}");
            assert!(a.row(1).0.is_empty());
        }
    }

    #[test]
    fn conjugate_gradient_solves_a_spd_system() {
        let a = tridiagonal(50);
        let want: Vec<f64> = (0..50).map(|i| f64::from(i) * 0.1 - 2.0).collect();
        let mut b = vec![0.0; 50];
        a.mul(&want, &mut b);
        let mut x = vec![0.0; 50];
        let report = conjugate_gradient(&a, &b, &mut x, 1e-12, 500);
        assert!(report.converged, "{report:?}");
        assert!(x.iter().zip(&want).all(|(x, w)| (x - w).abs() < 1e-8));
    }

    /// `‖b − A x‖ / ‖b‖`.
    fn relative_residual(a: &Csr, b: &[f64], x: &[f64]) -> f64 {
        let mut ax = vec![0.0; b.len()];
        a.mul(x, &mut ax);
        let r: f64 = b.iter().zip(&ax).map(|(b, ax)| (b - ax) * (b - ax)).sum();
        (r / dot(b, b)).sqrt()
    }

    #[test]
    fn an_empty_row_keeps_the_rows_after_it() {
        // Row 1 has no entries (a variable no row of the system touches).
        let a = Csr::from_triplets(3, vec![(0, 0, 2.0), (2, 2, 3.0), (2, 0, 1.0)]);
        assert_eq!(a.diagonal(), vec![2.0, 0.0, 3.0]);
        let mut y = vec![0.0; 3];
        a.mul(&[1.0, 5.0, 1.0], &mut y);
        assert_eq!(y, vec![2.0, 0.0, 4.0]);
    }

    #[test]
    fn conjugate_gradient_reaches_the_tolerance_relative_to_b() {
        // A long, ill-conditioned chain: the residual falls slowly, so an unsquared tolerance (1e-2 here) stops far short.
        let a = tridiagonal(400);
        let b: Vec<f64> = (0..400).map(|i| f64::from(i % 7) - 3.0).collect();
        let mut x = vec![0.0; 400];
        let report = conjugate_gradient(&a, &b, &mut x, 1e-4, 2000);
        assert!(report.converged, "{report:?}");
        let residual = relative_residual(&a, &b, &x);
        assert!(residual <= 1e-4, "{residual}");
        assert!(
            residual > 1e-9,
            "stops at the tolerance, not past it: {residual}"
        );
    }

    #[test]
    fn conjugate_gradient_uses_its_whole_iteration_budget() {
        let a = tridiagonal(60);
        let b: Vec<f64> = (0..60).map(|i| f64::from(i % 7) - 3.0).collect();
        let mut x = vec![0.0; 60];
        let report = conjugate_gradient(&a, &b, &mut x, 1e-10, 40);
        assert!(!report.converged);
        assert_eq!(report.iterations, 40);
        let mut x = vec![0.0; 60];
        let report = conjugate_gradient(&a, &b, &mut x, 1e-10, 100);
        assert!(report.converged && report.iterations > 25, "{report:?}");
    }

    #[test]
    fn jacobi_preconditioning_solves_a_badly_scaled_diagonal_at_once() {
        let n = 12u32;
        let a = Csr::from_triplets(
            n as usize,
            (0..n).map(|i| (i, i, 10f64.powi(i as i32 % 6))).collect(),
        );
        let b: Vec<f64> = (0..n).map(|i| f64::from(i) + 1.0).collect();
        let mut x = vec![0.0; n as usize];
        let report = conjugate_gradient(&a, &b, &mut x, 1e-12, 100);
        // Plain CG needs one iteration per distinct eigenvalue (six here).
        assert_eq!(report.iterations, 1, "{report:?}");
        assert!(relative_residual(&a, &b, &x) <= 1e-12);
    }

    #[test]
    fn conjugate_gradient_starts_from_the_given_guess() {
        let a = tridiagonal(30);
        let want: Vec<f64> = (0..30).map(|i| f64::from(i) * 0.25 - 1.0).collect();
        let mut b = vec![0.0; 30];
        a.mul(&want, &mut b);
        let mut x = want.clone();
        let report = conjugate_gradient(&a, &b, &mut x, 1e-9, 100);
        assert_eq!(report.iterations, 0, "{report:?}");
        assert_eq!(x, want);
    }
}
