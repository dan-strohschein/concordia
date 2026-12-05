//! A fill-reducing elimination order for a sparse symmetric matrix: geometric nested dissection.

use crate::geom::{V3, longest_axis};
use crate::solve::Csr;

/// Regions this small are ordered as they are, ascending.
const LEAF: usize = 64;

/// `order[new] = old`: halves the rows at the median point along the longest axis, the separator last.
pub(crate) fn nested_dissection(a: &Csr, points: &[V3]) -> Vec<u32> {
    debug_assert_eq!(points.len(), a.rows());
    let mut order = Vec::with_capacity(a.rows());
    let mut right = vec![false; a.rows()];
    dissect(
        a,
        points,
        (0..a.rows() as u32).collect(),
        &mut right,
        &mut order,
    );
    debug_assert_eq!(order.len(), a.rows());
    order
}

/// Appends `region`'s rows to `order`: each half's (recursively), then the rows that couple them.
fn dissect(a: &Csr, points: &[V3], mut region: Vec<u32>, right: &mut [bool], order: &mut Vec<u32>) {
    if region.len() <= LEAF {
        region.sort_unstable();
        order.extend(region);
        return;
    }
    let axis = longest_axis(
        &region
            .iter()
            .map(|&r| points[r as usize])
            .collect::<Vec<_>>(),
    );
    region.sort_by(|&i, &j| {
        points[i as usize][axis]
            .total_cmp(&points[j as usize][axis])
            .then(i.cmp(&j))
    });
    let high = region.split_off(region.len() / 2);
    for &r in &high {
        right[r as usize] = true;
    }
    let (mut separator, low): (Vec<u32>, Vec<u32>) = region
        .into_iter()
        .partition(|&r| a.row(r as usize).0.iter().any(|&c| right[c as usize]));
    for &r in &high {
        right[r as usize] = false;
    }
    dissect(a, points, low, right, order);
    dissect(a, points, high, right, order);
    separator.sort_unstable();
    order.extend(separator);
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// The 5-point Laplacian (plus `shift` on the diagonal) of a `side × side` grid, with its points.
    pub(crate) fn grid_laplacian(side: u32, shift: f64) -> (Csr, Vec<V3>) {
        let id = |x: u32, y: u32| y * side + x;
        let mut t = Vec::new();
        for y in 0..side {
            for x in 0..side {
                let mut degree = 0.0;
                for (dx, dy) in [(-1i32, 0i32), (1, 0), (0, -1), (0, 1)] {
                    let (nx, ny) = (x as i32 + dx, y as i32 + dy);
                    if nx >= 0 && ny >= 0 && (nx as u32) < side && (ny as u32) < side {
                        t.push((id(x, y), id(nx as u32, ny as u32), -1.0));
                        degree += 1.0;
                    }
                }
                t.push((id(x, y), id(x, y), degree + shift));
            }
        }
        let points = (0..side * side)
            .map(|i| [f64::from(i % side), f64::from(i / side), 0.0])
            .collect();
        (Csr::from_triplets((side * side) as usize, t), points)
    }

    #[test]
    fn nested_dissection_is_a_permutation() {
        let (a, points) = grid_laplacian(23, 0.0);
        let mut order = nested_dissection(&a, &points);
        assert_eq!(order.len(), a.rows());
        order.sort_unstable();
        assert!(order.iter().enumerate().all(|(i, &o)| o as usize == i));
    }

    #[test]
    fn nested_dissection_puts_a_separator_last() {
        // On a 20 × 20 grid the first cut is the column x = 9 (the left half's border with the right).
        let (a, points) = grid_laplacian(20, 0.0);
        let order = nested_dissection(&a, &points);
        let tail = &order[order.len() - 20..];
        assert!(
            tail.iter().all(|&v| points[v as usize][0] == 9.0),
            "{tail:?}"
        );
        assert_eq!(order, nested_dissection(&a, &points), "deterministic");
    }

    #[test]
    fn a_small_matrix_keeps_its_order() {
        let (a, points) = grid_laplacian(5, 0.0);
        assert_eq!(
            nested_dissection(&a, &points),
            (0..25).collect::<Vec<u32>>()
        );
    }

    #[test]
    fn ties_on_the_cut_axis_go_by_row_index() {
        // No couplings, so no separators. Rows 0..=64 lie left (x = −i, so the first cut leaves them in descending
        // index order), all at y = 0 except row 0 at y = 1000; rows 65.. lie far right. The left half is then cut
        // along y through 64 tied rows: the index tie-break sends rows 1..=32 low, not 33..=64.
        let n = 130u32;
        let a = Csr::from_triplets(n as usize, (0..n).map(|i| (i, i, 1.0)).collect());
        let points: Vec<V3> = (0..n)
            .map(|i| {
                let i = f64::from(i);
                if i <= 64.0 {
                    [-i, if i == 0.0 { 1000.0 } else { 0.0 }, 0.0]
                } else {
                    [1000.0 + i, 0.0, 0.0]
                }
            })
            .collect();
        let order = nested_dissection(&a, &points);
        assert_eq!(&order[..32], &(1..=32).collect::<Vec<u32>>()[..]);
        assert_eq!(
            &order[32..65],
            &[0].into_iter().chain(33..=64).collect::<Vec<u32>>()[..]
        );
    }
}
