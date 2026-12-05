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

/// The factor `L` of a permuted symmetric positive definite matrix, stored by columns.
#[derive(Debug, Clone)]
pub(crate) struct Cholesky {
    /// `order[new] = old`.
    order: Vec<u32>,
}

impl Cholesky {
    /// Factors `a` (symmetric) in `order` (`order[new] = old`); refuses factors over `max_entries` entries.
    pub(crate) fn factor(
        a: &Csr,
        order: Vec<u32>,
        max_entries: usize,
    ) -> Result<Self, FactorError> {
        debug_assert_eq!(order.len(), a.rows());
        let _ = max_entries;
        Err(FactorError::NotPositiveDefinite { row: 0 })
    }

    /// Entries in `L`, the diagonal included.
    pub(crate) fn entries(&self) -> usize {
        self.order.len()
    }

    /// Solves `A x = b`.
    pub(crate) fn solve(&self, b: &[f64]) -> Vec<f64> {
        b.to_vec()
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
        let a = Csr::from_triplets(
            2,
            vec![(0, 0, 4.0), (0, 1, 2.0), (1, 0, 2.0), (1, 1, 3.0)],
        );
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
        let indefinite = Csr::from_triplets(2, vec![(0, 0, 1.0), (0, 1, 2.0), (1, 0, 2.0), (1, 1, 1.0)]);
        assert_eq!(
            Cholesky::factor(&indefinite, vec![0, 1], usize::MAX).unwrap_err(),
            FactorError::NotPositiveDefinite { row: 1 }
        );
    }

    #[test]
    fn cholesky_refuses_fill_past_the_budget() {
        let (a, _) = grid_laplacian(20, 1.0);
        let natural: Vec<u32> = (0..400).collect();
        let full = Cholesky::factor(&a, natural.clone(), usize::MAX).unwrap().entries();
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
}
