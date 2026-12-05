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
}
