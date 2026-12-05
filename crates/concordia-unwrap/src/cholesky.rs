//! A sparse Cholesky factorisation `P A Pᵀ = L Lᵀ` (up-looking, row by row along the elimination tree) in `f64`.

use crate::solve::Csr;

/// Why a matrix was not factored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FactorError {
    /// A pivot was not clearly positive (the matrix is singular or indefinite) at this permuted row.
    NotPositiveDefinite {
        /// Permuted row of the failing pivot.
        row: usize,
    },
    /// The factor would hold more than the allowed number of entries.
    TooMuchFill {
        /// Entries the factor would hold.
        entries: usize,
    },
}

/// Unset entries of the elimination tree and its work arrays.
const NONE: usize = usize::MAX;

/// A pivot must exceed this fraction of its matrix diagonal entry, or the matrix counts as singular.
const PIVOT_FLOOR: f64 = 1e-12;

/// The factor `L` of a permuted symmetric positive definite matrix, stored by columns.
#[derive(Debug, Clone)]
pub(crate) struct Cholesky {
    /// `order[new] = old`.
    order: Vec<u32>,
    /// Where each column starts in `rows` / `vals`; the diagonal comes first, then rows ascending.
    col_start: Vec<usize>,
    /// Row of each entry.
    rows: Vec<u32>,
    /// Value of each entry.
    vals: Vec<f64>,
}

/// `P A Pᵀ` read row by row from `a` without forming it.
struct Permuted<'a> {
    a: &'a Csr,
    order: &'a [u32],
    inverse: Vec<u32>,
}

impl Permuted<'_> {
    /// Entries `(column, value)` of permuted row `k` at or left of the diagonal.
    fn lower(&self, k: usize) -> impl Iterator<Item = (usize, f64)> + '_ {
        let (cols, vals) = self.a.row(self.order[k] as usize);
        cols.iter()
            .zip(vals)
            .map(|(&c, &v)| (self.inverse[c as usize] as usize, v))
            .filter(move |&(i, _)| i <= k)
    }
}

/// Whether `order` holds each of `0..n` exactly once.
fn is_permutation(order: &[u32], n: usize) -> bool {
    let mut seen = vec![false; n];
    order.len() == n
        && order
            .iter()
            .all(|&o| (o as usize) < n && !std::mem::replace(&mut seen[o as usize], true))
}

/// The elimination tree's parent of every permuted row (`NONE` for roots).
fn elimination_tree(m: &Permuted<'_>, n: usize) -> Vec<usize> {
    let mut parent = vec![NONE; n];
    let mut ancestor = vec![NONE; n];
    for k in 0..n {
        for (mut i, _) in m.lower(k) {
            while i != NONE && i < k {
                let next = ancestor[i];
                ancestor[i] = k;
                if next == NONE {
                    parent[i] = k;
                }
                i = next;
            }
        }
    }
    parent
}

/// Row `k`'s off-diagonal pattern of `L` in a topological order, written to `pattern[top..]`; returns `top`.
fn row_pattern(
    m: &Permuted<'_>,
    k: usize,
    parent: &[usize],
    mark: &mut [usize],
    path: &mut Vec<usize>,
    pattern: &mut [usize],
) -> usize {
    let mut top = pattern.len();
    mark[k] = k;
    for (mut i, _) in m.lower(k) {
        path.clear();
        while i != NONE && mark[i] != k {
            path.push(i);
            mark[i] = k;
            i = parent[i];
        }
        while let Some(j) = path.pop() {
            top -= 1;
            pattern[top] = j;
        }
    }
    top
}

impl Cholesky {
    /// Factors `a` (symmetric) in `order` (`order[new] = old`, a permutation); refuses factors over `max_entries` entries.
    pub(crate) fn factor(
        a: &Csr,
        order: Vec<u32>,
        max_entries: usize,
    ) -> Result<Self, FactorError> {
        let n = a.rows();
        debug_assert!(is_permutation(&order, n));
        let mut inverse = vec![0u32; n];
        for (new, &old) in order.iter().enumerate() {
            inverse[old as usize] = new as u32;
        }
        let m = Permuted {
            a,
            order: &order,
            inverse,
        };
        let parent = elimination_tree(&m, n);
        let mut mark = vec![NONE; n];
        let mut path = Vec::new();
        let mut pattern = vec![0usize; n];
        let mut counts = vec![1usize; n];
        for k in 0..n {
            let top = row_pattern(&m, k, &parent, &mut mark, &mut path, &mut pattern);
            for &j in &pattern[top..] {
                counts[j] += 1;
            }
        }
        let entries: usize = counts.iter().sum();
        if entries > max_entries {
            return Err(FactorError::TooMuchFill { entries });
        }
        let mut col_start = Vec::with_capacity(n + 1);
        col_start.push(0);
        for &c in &counts {
            col_start.push(col_start.last().copied().unwrap_or(0) + c);
        }
        let mut l = Self {
            order: Vec::new(),
            col_start,
            rows: vec![0; entries],
            vals: vec![0.0; entries],
        };
        l.numeric(&m, &parent, &mut mark)?;
        l.order = order;
        Ok(l)
    }

    /// Fills the factor's values row by row.
    fn numeric(
        &mut self,
        m: &Permuted<'_>,
        parent: &[usize],
        mark: &mut [usize],
    ) -> Result<(), FactorError> {
        let n = parent.len();
        mark.fill(NONE);
        let mut next: Vec<usize> = self.col_start[..n].iter().map(|&s| s + 1).collect();
        let mut x = vec![0.0; n];
        let mut path = Vec::new();
        let mut pattern = vec![0usize; n];
        for k in 0..n {
            let top = row_pattern(m, k, parent, mark, &mut path, &mut pattern);
            for (i, v) in m.lower(k) {
                x[i] += v;
            }
            let diagonal = x[k];
            let mut d = diagonal;
            x[k] = 0.0;
            for &j in &pattern[top..] {
                let start = self.col_start[j];
                let lkj = x[j] / self.vals[start];
                x[j] = 0.0;
                for q in start + 1..next[j] {
                    x[self.rows[q] as usize] -= self.vals[q] * lkj;
                }
                d -= lkj * lkj;
                self.rows[next[j]] = k as u32;
                self.vals[next[j]] = lkj;
                next[j] += 1;
            }
            if !(diagonal > 0.0 && d > PIVOT_FLOOR * diagonal && d.is_finite()) {
                return Err(FactorError::NotPositiveDefinite { row: k });
            }
            self.rows[self.col_start[k]] = k as u32;
            self.vals[self.col_start[k]] = d.sqrt();
        }
        Ok(())
    }

    /// Entries in `L`, the diagonal included.
    #[cfg(test)]
    pub(crate) fn entries(&self) -> usize {
        self.vals.len()
    }

    /// Solves `A x = b`.
    pub(crate) fn solve(&self, b: &[f64]) -> Vec<f64> {
        debug_assert_eq!(b.len(), self.order.len());
        let mut y: Vec<f64> = self.order.iter().map(|&o| b[o as usize]).collect();
        for j in 0..y.len() {
            let (start, end) = (self.col_start[j], self.col_start[j + 1]);
            y[j] /= self.vals[start];
            let yj = y[j];
            for q in start + 1..end {
                y[self.rows[q] as usize] -= self.vals[q] * yj;
            }
        }
        for j in (0..y.len()).rev() {
            let (start, end) = (self.col_start[j], self.col_start[j + 1]);
            let mut s = y[j];
            for q in start + 1..end {
                s -= self.vals[q] * y[self.rows[q] as usize];
            }
            y[j] = s / self.vals[start];
        }
        let mut x = vec![0.0; y.len()];
        for (k, &o) in self.order.iter().enumerate() {
            x[o as usize] = y[k];
        }
        x
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::order::nested_dissection;
    use crate::order::tests::grid_laplacian;

    /// `‖b − A x‖ / ‖b‖`.
    fn relative_residual(a: &Csr, b: &[f64], x: &[f64]) -> f64 {
        let mut ax = vec![0.0; b.len()];
        a.mul(x, &mut ax);
        let r: f64 = b.iter().zip(&ax).map(|(b, ax)| (b - ax) * (b - ax)).sum();
        let bb: f64 = b.iter().map(|b| b * b).sum();
        (r / bb).sqrt()
    }

    fn rhs(n: usize) -> Vec<f64> {
        (0..n).map(|i| f64::from(i as u32 % 11) - 5.0).collect()
    }

    #[test]
    fn cholesky_solves_a_spd_system_in_any_order() {
        let (a, points) = grid_laplacian(30, 1e-3);
        let b = rhs(a.rows());
        for order in [
            (0..a.rows() as u32).collect(),
            (0..a.rows() as u32).rev().collect(),
            nested_dissection(&a, &points),
        ] {
            let l = Cholesky::factor(&a, order, usize::MAX).unwrap();
            let x = l.solve(&b);
            let residual = relative_residual(&a, &b, &x);
            assert!(residual < 1e-12, "{residual}");
        }
    }

    #[test]
    fn cholesky_solves_a_dense_block_exactly() {
        // [[4, 2], [2, 3]] x = [2, 1] → x = [0.5, 0].
        let a = Csr::from_triplets(2, vec![(0, 0, 4.0), (0, 1, 2.0), (1, 0, 2.0), (1, 1, 3.0)]);
        let l = Cholesky::factor(&a, vec![0, 1], usize::MAX).unwrap();
        assert_eq!(l.entries(), 3);
        assert_eq!(l.solve(&[2.0, 1.0]), vec![0.5, 0.0]);
    }

    #[test]
    fn cholesky_refuses_a_singular_matrix() {
        // A pure Laplacian: constants are in its null space.
        let (a, points) = grid_laplacian(12, 0.0);
        let order = nested_dissection(&a, &points);
        assert!(matches!(
            Cholesky::factor(&a, order, usize::MAX),
            Err(FactorError::NotPositiveDefinite { .. })
        ));
        let indefinite =
            Csr::from_triplets(2, vec![(0, 0, 1.0), (0, 1, 2.0), (1, 0, 2.0), (1, 1, 1.0)]);
        assert_eq!(
            Cholesky::factor(&indefinite, vec![0, 1], usize::MAX).unwrap_err(),
            FactorError::NotPositiveDefinite { row: 1 }
        );
    }

    #[test]
    fn cholesky_refuses_fill_past_the_budget() {
        let (a, _) = grid_laplacian(20, 1.0);
        let natural: Vec<u32> = (0..400).collect();
        let full = Cholesky::factor(&a, natural.clone(), usize::MAX)
            .unwrap()
            .entries();
        // Banded in natural order: about 20 entries below each diagonal.
        assert!(full > 400 * 15, "{full}");
        assert_eq!(
            Cholesky::factor(&a, natural.clone(), full - 1).unwrap_err(),
            FactorError::TooMuchFill { entries: full }
        );
        assert!(Cholesky::factor(&a, natural, full).is_ok());
    }

    #[test]
    fn nested_dissection_fills_less_than_the_natural_order() {
        let (a, points) = grid_laplacian(64, 1.0);
        let natural = Cholesky::factor(&a, (0..a.rows() as u32).collect(), usize::MAX)
            .unwrap()
            .entries();
        let dissected = Cholesky::factor(&a, nested_dissection(&a, &points), usize::MAX)
            .unwrap()
            .entries();
        assert!(dissected * 2 < natural, "{dissected} vs {natural}");
    }

    #[test]
    fn an_empty_matrix_factors_to_nothing() {
        let a = Csr::from_triplets(0, Vec::new());
        let l = Cholesky::factor(&a, Vec::new(), usize::MAX).unwrap();
        assert_eq!(l.entries(), 0);
        assert!(l.solve(&[]).is_empty());
    }

    #[test]
    fn a_pivot_under_the_floor_is_refused() {
        let pair = |e: f64| {
            Csr::from_triplets(
                2,
                vec![(0, 0, 1.0), (0, 1, 1.0), (1, 0, 1.0), (1, 1, 1.0 + e)],
            )
        };
        // Pivots 0 and ~1e-14 (under 1e-12 of the diagonal) are singular; ~1e-10 is a valid pivot.
        for e in [0.0, 1e-14] {
            assert_eq!(
                Cholesky::factor(&pair(e), vec![0, 1], usize::MAX).unwrap_err(),
                FactorError::NotPositiveDefinite { row: 1 },
                "{e}"
            );
        }
        assert!(Cholesky::factor(&pair(1e-10), vec![0, 1], usize::MAX).is_ok());
    }

    #[test]
    fn nested_dissection_fill_on_a_grid_is_pinned() {
        // The exact fill pins the ordering (leaf size, halving, separator choice, flag resets).
        let (a, points) = grid_laplacian(64, 1.0);
        let l = Cholesky::factor(&a, nested_dissection(&a, &points), usize::MAX).unwrap();
        assert_eq!(l.entries(), 112_582);
    }
}
