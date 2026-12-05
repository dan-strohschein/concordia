//! Least squares conformal maps (Lévy et al. 2002) with two pinned boundary vertices.

use crate::cholesky::Cholesky;
use crate::geom::{V2, V3, add, cross, dot, length, normalize, plane_basis, sub};
use crate::order::nested_dissection;
use crate::solve::{Csr, conjugate_gradient};

/// One chart's own vertices and triangles (indices into `positions`).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ChartMesh {
    /// Chart-local vertex positions.
    pub positions: Vec<V3>,
    /// Triangles over `positions`.
    pub triangles: Vec<[u32; 3]>,
}

/// Conjugate-gradient limits for the LSCM solve.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct SolverLimits {
    /// Relative residual to stop at.
    pub tolerance: f64,
    /// Iteration cap.
    pub max_iterations: u32,
}

/// One real row of the LSCM system: three `(vertex, [u coefficient, v coefficient])` entries.
type Row = [(u32, [f64; 2]); 3];

/// How the LSCM normal equations are solved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Solver {
    /// Sparse Cholesky, falling back to conjugate gradients when the system is singular or fills too much.
    Direct,
    /// Jacobi-preconditioned conjugate gradients from the planar projection (15.1a's solver, the tests' reference).
    #[cfg(test)]
    ConjugateGradient,
}

/// Flattens a chart conformally; vertices the energy does not reach stay at their planar projection.
pub(crate) fn flatten(chart: &ChartMesh, limits: SolverLimits) -> Vec<V2> {
    flatten_by(chart, limits, Solver::Direct)
}

/// [`flatten`] with a chosen solver.
fn flatten_by(chart: &ChartMesh, limits: SolverLimits, solver: Solver) -> Vec<V2> {
    let projected = project_to_plane(chart);
    let rows = conformal_rows(chart);
    let Some(pins) = pin_pair(chart) else {
        return projected;
    };
    let mut fixed = vec![true; chart.positions.len()];
    for row in &rows {
        for &(v, _) in row {
            fixed[v as usize] = false;
        }
    }
    fixed[pins.0 as usize] = true;
    fixed[pins.1 as usize] = true;
    solve_free(&rows, &fixed, projected, limits, solver)
}

/// Projects the chart onto the plane orthogonal to its area-weighted normal.
fn project_to_plane(chart: &ChartMesh) -> Vec<V2> {
    let mut sum = [0.0; 3];
    for t in &chart.triangles {
        let [a, b, c] = t.map(|v| chart.positions[v as usize]);
        sum = add(sum, cross(sub(b, a), sub(c, a)));
    }
    let n = normalize(sum).unwrap_or([0.0, 0.0, 1.0]);
    let (t, b) = plane_basis(n);
    chart
        .positions
        .iter()
        .map(|&p| [dot(p, t), dot(p, b)])
        .collect()
}

/// The two real rows per non-degenerate triangle, weighted by `1/√(2·area)`.
fn conformal_rows(chart: &ChartMesh) -> Vec<Row> {
    let mut rows = Vec::with_capacity(chart.triangles.len() * 2);
    for t in &chart.triangles {
        let [p0, p1, p2] = t.map(|v| chart.positions[v as usize]);
        let e1 = sub(p1, p0);
        let x2 = length(e1);
        if x2 == 0.0 {
            continue;
        }
        let e2 = sub(p2, p0);
        let x3 = dot(e2, e1) / x2;
        let y3 = length(cross(e1, e2)) / x2;
        let d = x2 * y3;
        if !(d > 0.0 && d.is_finite()) {
            continue;
        }
        let w = 1.0 / d.sqrt();
        // W_j = edge opposite corner j: P3-P2, P1-P3, P2-P1 with P1=(0,0), P2=(x2,0), P3=(x3,y3).
        let ws = [[(x3 - x2) * w, y3 * w], [-x3 * w, -y3 * w], [x2 * w, 0.0]];
        rows.push([0, 1, 2].map(|j| (t[j], [ws[j][0], -ws[j][1]])));
        rows.push([0, 1, 2].map(|j| (t[j], [ws[j][1], ws[j][0]])));
    }
    rows
}

/// The approximate farthest pair of boundary vertices (double sweep from the lowest boundary id).
fn pin_pair(chart: &ChartMesh) -> Option<(u32, u32)> {
    let boundary = boundary_vertices(chart);
    let farthest_from = |from: u32| -> u32 {
        let origin = chart.positions[from as usize];
        let mut best = (from, -1.0);
        for &v in &boundary {
            let d = length(sub(chart.positions[v as usize], origin));
            if d > best.1 {
                best = (v, d);
            }
        }
        best.0
    };
    let a = farthest_from(*boundary.first()?);
    let b = farthest_from(a);
    (a != b && chart.positions[a as usize] != chart.positions[b as usize]).then_some((a, b))
}

/// Vertices on edges used by exactly one triangle, ascending; every vertex for a closed chart.
fn boundary_vertices(chart: &ChartMesh) -> Vec<u32> {
    let mut edges: Vec<(u32, u32)> = chart
        .triangles
        .iter()
        .flat_map(|t| (0..3).map(move |k| (t[k].min(t[(k + 1) % 3]), t[k].max(t[(k + 1) % 3]))))
        .filter(|e| e.0 != e.1)
        .collect();
    edges.sort_unstable();
    let mut on = vec![false; chart.positions.len()];
    for group in edges.chunk_by(|a, b| a == b) {
        if group.len() == 1 {
            on[group[0].0 as usize] = true;
            on[group[0].1 as usize] = true;
        }
    }
    let boundary: Vec<u32> = (0..on.len() as u32).filter(|&v| on[v as usize]).collect();
    if boundary.is_empty() {
        (0..chart.positions.len() as u32).collect()
    } else {
        boundary
    }
}

/// Solves the normal equations for the free vertices; fixed vertices keep `initial`.
fn solve_free(
    rows: &[Row],
    fixed: &[bool],
    initial: Vec<V2>,
    limits: SolverLimits,
    solver: Solver,
) -> Vec<V2> {
    let (slot, free) = free_slots(fixed);
    let n = 2 * free as usize;
    let mut matrix = normal_pattern(rows, &slot, free);
    let mut rhs = vec![0.0; n];
    accumulate_normal_equations(rows, &slot, &initial, &mut matrix, &mut rhs);
    let mut x = vec![0.0; n];
    for v in 0..fixed.len() {
        if !fixed[v] {
            let s = 2 * slot[v] as usize;
            x[s] = initial[v][0];
            x[s + 1] = initial[v][1];
        }
    }
    let exact = match solver {
        Solver::Direct => solve_direct(&matrix, &rhs, &x),
        #[cfg(test)]
        Solver::ConjugateGradient => None,
    };
    match exact {
        Some(exact) => x = exact,
        None => {
            conjugate_gradient(
                &matrix,
                &rhs,
                &mut x,
                limits.tolerance,
                limits.max_iterations,
            );
        }
    }
    let mut uvs = initial;
    for v in 0..fixed.len() {
        if !fixed[v] {
            let s = 2 * slot[v] as usize;
            uvs[v] = [x[s], x[s + 1]];
        }
    }
    uvs
}

/// Each free vertex's index among the free vertices (`u32::MAX` when fixed), and how many are free.
fn free_slots(fixed: &[bool]) -> (Vec<u32>, u32) {
    let mut slot = vec![u32::MAX; fixed.len()];
    let mut free = 0u32;
    for (v, &is_fixed) in fixed.iter().enumerate() {
        if !is_fixed {
            slot[v] = free;
            free += 1;
        }
    }
    (slot, free)
}

/// The normal equations' pattern, all `-0.0`: a full 2×2 block (u, v) for every pair of free vertices sharing a row.
fn normal_pattern(rows: &[Row], slot: &[u32], free: u32) -> Csr {
    let mut pairs: Vec<(u32, u32)> = Vec::with_capacity(rows.len() * 9);
    for row in rows {
        for &(a, _) in row {
            for &(b, _) in row {
                let (sa, sb) = (slot[a as usize], slot[b as usize]);
                if sa != u32::MAX && sb != u32::MAX {
                    pairs.push((sa, sb));
                }
            }
        }
    }
    pairs.sort_unstable();
    pairs.dedup();
    let mut row_start = Vec::with_capacity(2 * free as usize + 1);
    row_start.push(0);
    let mut cols = Vec::with_capacity(pairs.len() * 4);
    let mut rest = pairs.as_slice();
    for s in 0..free {
        let count = rest.iter().take_while(|p| p.0 == s).count();
        let (neighbours, tail) = rest.split_at(count);
        rest = tail;
        for _ in 0..2 {
            cols.extend(neighbours.iter().flat_map(|&(_, t)| [2 * t, 2 * t + 1]));
            row_start.push(cols.len());
        }
    }
    Csr::zeros(row_start, cols)
}

/// Adds every row's `cᵀc` into `matrix` and its fixed-vertex terms into `rhs`, rows in order.
///
/// Each entry gets at most one term per row (a row's vertices are distinct), so its sum runs in row order.
fn accumulate_normal_equations(
    rows: &[Row],
    slot: &[u32],
    initial: &[V2],
    matrix: &mut Csr,
    rhs: &mut [f64],
) {
    for row in rows {
        for &(vp, cp) in row {
            let sp = slot[vp as usize];
            if sp == u32::MAX {
                continue;
            }
            let u_row = 2 * sp as usize;
            for &(vq, cq) in row {
                let sq = slot[vq as usize];
                if sq == u32::MAX {
                    let value = initial[vq as usize];
                    for (pv, &c_p) in cp.iter().enumerate() {
                        for (&c_q, &known) in cq.iter().zip(&value) {
                            rhs[u_row + pv] -= c_p * c_q * known;
                        }
                    }
                    continue;
                }
                let at = matrix.offset(u_row, 2 * sq);
                debug_assert!(at.is_some(), "block ({sp}, {sq}) is not in the pattern");
                let Some(at) = at else { continue };
                for (pv, &c_p) in cp.iter().enumerate() {
                    for (qv, &c_q) in cq.iter().enumerate() {
                        matrix.add_at(u_row + pv, at + qv, c_p * c_q);
                    }
                }
            }
        }
    }
}

/// The factor may hold at most this many times the matrix's entries before the solve falls back to CG.
const MAX_FILL_RATIO: usize = 32;

/// Solves `A x = b` by sparse Cholesky in nested-dissection order of the unknowns' planar `guess` positions.
///
/// `None` when the system is singular or its factor would be too large.
fn solve_direct(a: &Csr, b: &[f64], guess: &[f64]) -> Option<Vec<f64>> {
    let points: Vec<V3> = (0..guess.len())
        .map(|i| [guess[i & !1], guess[i | 1], 0.0])
        .collect();
    let order = nested_dissection(a, &points);
    let factor = Cholesky::factor(a, order, a.entries().saturating_mul(MAX_FILL_RATIO)).ok()?;
    let x = factor.solve(b);
    x.iter().all(|c| c.is_finite()).then_some(x)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::scale;

    const LIMITS: SolverLimits = SolverLimits {
        tolerance: 1e-12,
        max_iterations: 5000,
    };

    /// An `n × n` grid with jittered vertices, in the plane spanned by `t` and `b`.
    fn grid(n: u32, t: V3, b: V3, bend: f64) -> ChartMesh {
        let mut positions = Vec::new();
        for y in 0..=n {
            for x in 0..=n {
                let jitter =
                    |k: u32| f64::from(k.wrapping_mul(2_654_435_761u32) >> 24) / 255.0 * 0.3 - 0.15;
                let (fx, fy) = (
                    f64::from(x) + jitter(x * 31 + y),
                    f64::from(y) + jitter(y * 17 + x + 7),
                );
                let lift = bend * (fx * 0.3).sin();
                positions.push(add(
                    add(scale(t, fx), scale(b, fy)),
                    scale(cross(t, b), lift),
                ));
            }
        }
        let triangles = (0..n)
            .flat_map(|y| {
                (0..n).flat_map(move |x| {
                    let v = y * (n + 1) + x;
                    [[v, v + 1, v + n + 2], [v, v + n + 2, v + n + 1]]
                })
            })
            .collect();
        ChartMesh {
            positions,
            triangles,
        }
    }

    fn tilted_basis() -> (V3, V3) {
        let n = normalize([0.2, 0.9, -0.4]).unwrap();
        plane_basis(n)
    }

    #[test]
    fn lscm_of_a_planar_patch_is_isometric() {
        let (t, b) = tilted_basis();
        let chart = grid(8, t, b, 0.0);
        let uvs = flatten(&chart, LIMITS);
        for tri in &chart.triangles {
            for k in 0..3 {
                let (i, j) = (tri[k] as usize, tri[(k + 1) % 3] as usize);
                let d3 = length(sub(chart.positions[i], chart.positions[j]));
                let d2 = ((uvs[i][0] - uvs[j][0]).powi(2) + (uvs[i][1] - uvs[j][1]).powi(2)).sqrt();
                assert!((d2 / d3 - 1.0).abs() < 1e-6, "edge {i}-{j}: {d2} vs {d3}");
            }
        }
    }

    #[test]
    fn lscm_of_a_curved_patch_has_no_flips() {
        let (t, b) = tilted_basis();
        let chart = grid(10, t, b, 1.5);
        let uvs = flatten(&chart, LIMITS);
        for tri in &chart.triangles {
            let [a, b, c] = tri.map(|v| uvs[v as usize]);
            assert!(crate::geom::signed_area2(a, b, c) > 0.0);
        }
    }

    #[test]
    fn pins_are_far_apart_on_the_boundary() {
        let (t, b) = tilted_basis();
        let chart = grid(4, t, b, 0.0);
        let (p, q) = pin_pair(&chart).unwrap();
        let d = length(sub(
            chart.positions[p as usize],
            chart.positions[q as usize],
        ));
        assert!(d > 5.0, "{d}");
    }

    #[test]
    fn a_closed_chart_pins_from_all_its_vertices() {
        let chart = ChartMesh {
            positions: vec![
                [0.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                [0.0, 0.0, 1.0],
            ],
            triangles: vec![[0, 2, 1], [0, 1, 3], [1, 2, 3], [0, 3, 2]],
        };
        assert!(pin_pair(&chart).is_some());
    }

    #[test]
    fn a_degenerate_triangle_adds_no_conformal_rows() {
        let (t, b) = tilted_basis();
        let mut chart = grid(6, t, b, 1.5);
        let rows = conformal_rows(&chart).len();
        // A corner repeated at a new index: one edge has length 0, the area is exactly 0.
        chart.positions.push(chart.positions[0]);
        let extra = chart.positions.len() as u32 - 1;
        chart.triangles.push([0, 1, extra]);
        assert_eq!(conformal_rows(&chart).len(), rows);
        let uvs = flatten(&chart, LIMITS);
        assert!(uvs.iter().flatten().all(|c| c.is_finite()));
        let projected = project_to_plane(&chart);
        assert!(
            uvs.iter()
                .zip(&projected)
                .any(|(u, p)| (u[0] - p[0]).abs() + (u[1] - p[1]).abs() > 1e-3)
        );
    }

    /// Largest coordinate difference between two layouts, relative to the first's extent.
    fn relative_difference(a: &[V2], b: &[V2]) -> f64 {
        let extent = a
            .iter()
            .flat_map(|p| p.iter())
            .fold(0.0f64, |m, c| m.max(c.abs()));
        let diff = a
            .iter()
            .zip(b)
            .map(|(p, q)| (p[0] - q[0]).abs().max((p[1] - q[1]).abs()))
            .fold(0.0f64, f64::max);
        diff / extent
    }

    #[test]
    fn solver_converges_to_the_same_answer() {
        // 15.1a's conjugate gradients, run to a much tighter tolerance than production, is the reference.
        let reference = SolverLimits {
            tolerance: 1e-13,
            max_iterations: 50_000,
        };
        let (t, b) = tilted_basis();
        for (n, bend) in [(8, 0.0), (10, 1.5), (24, 2.0), (40, 0.7)] {
            let chart = grid(n, t, b, bend);
            let want = flatten_by(&chart, reference, Solver::ConjugateGradient);
            let got = flatten_by(&chart, LIMITS, Solver::Direct);
            let d = relative_difference(&want, &got);
            assert!(d < 1e-9, "grid {n}, bend {bend}: {d}");
            assert_eq!(got, flatten(&chart, LIMITS), "flatten is the direct solve");
        }
    }

    #[test]
    fn a_singular_system_falls_back_to_conjugate_gradients() {
        // Two triangles sharing only a vertex: each can turn about it, so the energy has a null space.
        let chart = ChartMesh {
            positions: vec![
                [0.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                [-1.0, 0.0, 0.2],
                [0.0, -1.0, 0.1],
            ],
            triangles: vec![[0, 1, 2], [0, 3, 4]],
        };
        let direct = flatten_by(&chart, LIMITS, Solver::Direct);
        assert!(direct.iter().flatten().all(|c| c.is_finite()));
        assert_eq!(
            direct,
            flatten_by(&chart, LIMITS, Solver::ConjugateGradient)
        );
    }
}
