//! Levels of detail (M21 21.89, ADR-0525): each level halves the triangles of the one before
//! until simplification stops paying, and its object-space error never falls.

use concordia_cluster::{ClusterInput, MAX_LODS, build_lods};

/// A UV sphere of `radius` with `segments` × `rings` quads (shared vertices, closed poles).
fn sphere(radius: f32, segments: u32, rings: u32) -> (Vec<[f32; 3]>, Vec<u32>) {
    let mut positions = Vec::new();
    for r in 0..=rings {
        let phi = std::f32::consts::PI * r as f32 / rings as f32;
        for s in 0..segments {
            let theta = std::f32::consts::TAU * s as f32 / segments as f32;
            positions.push([
                radius * phi.sin() * theta.cos(),
                radius * phi.cos(),
                radius * phi.sin() * theta.sin(),
            ]);
        }
    }
    let at = |r: u32, s: u32| r * segments + s % segments;
    let mut indices = Vec::new();
    for r in 0..rings {
        for s in 0..segments {
            let (a, b, c, d) = (at(r, s), at(r, s + 1), at(r + 1, s), at(r + 1, s + 1));
            indices.extend([a, c, b, b, c, d]);
        }
    }
    (positions, indices)
}

#[test]
fn a_dense_sphere_gets_halving_levels_with_growing_bounded_error() {
    let (positions, indices) = sphere(2.0, 64, 32);
    let input = ClusterInput::new(&positions, &indices, None).unwrap();
    let levels = build_lods(&input).unwrap();
    assert!(
        levels.len() >= 3 && levels.len() <= MAX_LODS,
        "{}",
        levels.len()
    );
    let mut last = (indices.len(), 0.0f32);
    for (k, level) in levels.iter().enumerate() {
        assert!(level.indices.len().is_multiple_of(3));
        assert!(
            level.indices.len() * 10 <= last.0 * 9,
            "level {k} saves too little"
        );
        assert!(level.error >= last.1, "level {k}'s error fell");
        // Object-space metres: at most half the 4 m extent, above nothing.
        assert!(
            level.error > 0.0 && level.error <= 2.0,
            "level {k}: {}",
            level.error
        );
        assert!(
            level
                .indices
                .iter()
                .all(|i| (*i as usize) < positions.len())
        );
        last = (level.indices.len(), level.error);
    }
}

#[test]
fn errors_scale_with_the_mesh_and_tiny_meshes_get_none() {
    let (small, indices) = sphere(1.0, 32, 16);
    let big: Vec<[f32; 3]> = small.iter().map(|p| p.map(|c| c * 10.0)).collect();
    let a = build_lods(&ClusterInput::new(&small, &indices, None).unwrap()).unwrap();
    let b = build_lods(&ClusterInput::new(&big, &indices, None).unwrap()).unwrap();
    // The chains may end a level apart and collapse in another order (meshoptimizer's float
    // rounding), but errors are object-space: ten times the mesh, several times the error.
    assert!(a.len().abs_diff(b.len()) <= 1 && !a.is_empty());
    for (x, y) in a.iter().zip(&b) {
        assert!(
            (4.0..=25.0).contains(&(y.error / x.error)),
            "{} vs {}",
            x.error,
            y.error
        );
    }
    let quad = [
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [1.0, 1.0, 0.0],
    ];
    let two = [0, 1, 2, 2, 1, 3];
    assert!(
        build_lods(&ClusterInput::new(&quad, &two, None).unwrap())
            .unwrap()
            .is_empty()
    );
}
