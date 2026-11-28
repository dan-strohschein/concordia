//! Graph colouring (M8 8.8b, ADR-0183): the stretch, bending and tether constraints in colours
//! that never share a moved vertex, so the GPU runs each colour in parallel as Gauss–Seidel.

mod common;

use std::collections::BTreeSet;

use concordia_cloth::{Batch, Cloth, ConstraintKind, SolverSettings, TetherMode, colour};

fn sheet_cloth() -> Cloth {
    let s = common::sheet();
    Cloth::from_sheet(
        &s.positions,
        &s.faces,
        &s.inv_masses,
        &SolverSettings::default(),
        Some(TetherMode::Euclidean),
    )
    .unwrap()
}

/// Asserts no vertex is moved twice within any batch.
fn assert_disjoint(name: &str, batches: &[Batch]) {
    for (k, batch) in batches.iter().enumerate() {
        let mut seen = BTreeSet::new();
        for v in batch.moved.iter().flatten() {
            assert!(
                seen.insert(*v),
                "{name}: batch {k} ({:?}) moves vertex {v} twice",
                batch.kind
            );
        }
    }
}

fn count(batches: &[Batch], kind: ConstraintKind) -> usize {
    batches
        .iter()
        .filter(|b| b.kind == kind)
        .map(|b| b.moved.len())
        .sum()
}

#[test]
fn colouring_never_puts_two_constraints_on_one_vertex_in_a_colour() {
    let (cape, _) = common::cape_cloth(&SolverSettings::default());
    for (name, cloth) in [("sheet", sheet_cloth()), ("cape", cape)] {
        let batches = cloth.batches();
        assert_disjoint(name, &batches);
        let kinds: Vec<ConstraintKind> = batches.iter().map(|b| b.kind).collect();
        assert!(kinds.is_sorted(), "{name}: solve order {kinds:?}");
        assert!(
            batches.iter().all(|b| !b.moved.is_empty()),
            "{name}: no empty colours"
        );
        assert!(count(&batches, ConstraintKind::Bend) > 0, "{name}: bending");
        assert!(
            count(&batches, ConstraintKind::Tether) > 0,
            "{name}: tethers"
        );
    }
    // Every constraint is coloured exactly once: the sheet's edges and its free vertices.
    let s = common::sheet();
    let edges: BTreeSet<(u32, u32)> = s
        .faces
        .iter()
        .flat_map(|&[a, b, c]| [(a, b), (b, c), (c, a)])
        .map(|(a, b)| (a.min(b), a.max(b)))
        .collect();
    let batches = sheet_cloth().batches();
    assert_eq!(count(&batches, ConstraintKind::Stretch), edges.len());
    assert_eq!(
        count(&batches, ConstraintKind::Tether),
        common::N * common::N - common::N
    );
    // A triangle's three edges all meet: three colours.
    assert_eq!(colour(3, &[[0, 1], [1, 2], [2, 0]]).unwrap(), [0, 1, 2]);
}

#[test]
fn colouring_is_deterministic() {
    assert_eq!(sheet_cloth().batches(), sheet_cloth().batches());
    let settings = SolverSettings::default();
    assert_eq!(
        common::cape_cloth(&settings).0.batches(),
        common::cape_cloth(&settings).0.batches()
    );
    // Greedy in order: each takes the lowest colour its vertices don't have yet.
    let chain = [[0, 1], [1, 2], [2, 0], [3, 4], [2, 3]];
    assert_eq!(colour(5, &chain).unwrap(), [0, 1, 2, 0, 3]);
    assert!(colour(2, &[[0, 5]]).is_err(), "a vertex past the last");
}
