//! Bad and pathological meshes: refused with the field named, or unwrapped validly; never a panic.

use std::num::NonZeroUsize;

use concordia_core::jobs::JobSystem;
use concordia_unwrap::{
    MetricSettings, UnwrapError, UnwrapInput, UnwrapSettings, Unwrapped, UvMesh, measure, unwrap,
};
use proptest::prelude::*;

/// A named test mesh: positions and a triangle list.
type Case<'a> = (&'a str, &'a [[f32; 3]], &'a [u32]);

fn jobs() -> JobSystem {
    JobSystem::new(NonZeroUsize::new(2).unwrap()).unwrap()
}

fn try_unwrap(positions: &[[f32; 3]], indices: &[u32]) -> Result<Unwrapped, UnwrapError> {
    unwrap_at(positions, indices, UnwrapSettings::default())
}

fn unwrap_at(
    positions: &[[f32; 3]],
    indices: &[u32],
    settings: UnwrapSettings,
) -> Result<Unwrapped, UnwrapError> {
    unwrap(&UnwrapInput { positions, indices }, &settings, &jobs())
}

/// A small atlas for the soups: packing cost scales with the resolution, the contract doesn't.
const SOUP_SETTINGS: UnwrapSettings = UnwrapSettings {
    resolution: 128,
    padding_texels: 2,
};

/// The structural contract: source triangles kept, `xref` consistent, UVs finite inside the unit square.
fn assert_structural(indices: &[u32], out: &Unwrapped) {
    assert_eq!(out.indices.len(), indices.len());
    assert_eq!(out.uvs.len(), out.xref.len());
    for (k, &i) in out.indices.iter().enumerate() {
        assert_eq!(out.xref[i as usize], indices[k], "corner {k}");
    }
    assert!(
        out.uvs
            .iter()
            .all(|uv| uv.iter().all(|c| c.is_finite() && (0.0..=1.0).contains(c))),
        "UVs outside the unit square"
    );
}

/// The full contract: structural, plus no flips or overlaps (for meshes f32 UVs can represent).
fn assert_valid(positions: &[[f32; 3]], indices: &[u32], out: &Unwrapped) {
    assert_structural(indices, out);
    if out.indices.is_empty() {
        return;
    }
    let p: Vec<[f32; 3]> = out.xref.iter().map(|&s| positions[s as usize]).collect();
    let m = measure(
        &UvMesh {
            positions: &p,
            indices: &out.indices,
            uvs: &out.uvs,
        },
        // Flips and overlaps don't depend on the texel grid; a small one keeps 5000 cases quick.
        &MetricSettings {
            resolution: 64,
            padding_texels: 0,
        },
    )
    .unwrap();
    assert_eq!((m.flips, m.overlaps), (0, 0), "{m:?}");
}

#[test]
fn bad_meshes_are_refused_not_panicked() {
    let tri = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
    let refused = |p: &[[f32; 3]], i: &[u32]| try_unwrap(p, i).unwrap_err().to_string();
    assert!(refused(&tri, &[0, 1]).starts_with("indices"));
    assert!(refused(&tri, &[0, 1, 3]).starts_with("indices[2]"));
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let p = [tri[0], [1.0, bad, 0.0], tri[2]];
        assert!(refused(&p, &[0, 1, 2]).starts_with("positions[1]"));
    }
    let settings = |resolution, padding_texels| {
        unwrap(
            &UnwrapInput {
                positions: &tri,
                indices: &[0, 1, 2],
            },
            &UnwrapSettings {
                resolution,
                padding_texels,
            },
            &jobs(),
        )
        .unwrap_err()
        .to_string()
    };
    assert!(settings(0, 0).starts_with("settings.resolution"));
    assert!(settings(1 << 20, 0).starts_with("settings.resolution"));
    assert!(settings(64, 9).starts_with("settings.padding_texels"));
}

#[test]
fn empty_meshes_unwrap_to_nothing() {
    let out = try_unwrap(&[[0.0; 3]; 4], &[]).unwrap();
    assert!(out.xref.is_empty() && out.uvs.is_empty() && out.indices.is_empty());
    assert_eq!(out.charts, 0);
}

#[test]
fn pathological_meshes_unwrap_validly() {
    let quad = [
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [1.0, 1.0, 0.0],
        [0.0, 1.0, 0.0],
        [5.0, 5.0, 5.0], // isolated
    ];
    let cases: &[Case<'_>] = &[
        ("isolated vertex", &quad, &[0, 1, 2, 0, 2, 3]),
        ("duplicate triangle", &quad, &[0, 1, 2, 0, 1, 2, 0, 2, 3]),
        ("opposite twin", &quad, &[0, 1, 2, 2, 1, 0, 0, 2, 3]),
        ("all corners one vertex", &quad, &[1, 1, 1, 0, 1, 2]),
        ("collinear", &quad, &[0, 1, 0, 0, 2, 0]),
        (
            "non-manifold fan",
            &[
                [0.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                [0.0, -1.0, 0.0],
                [0.0, 0.0, 1.0],
            ],
            &[0, 1, 2, 1, 0, 3, 1, 0, 4],
        ),
    ];
    for (name, p, i) in cases {
        let out = try_unwrap(p, i).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_valid(p, i, &out);
        if *name == "isolated vertex" {
            assert!(
                out.xref.iter().all(|&s| s != 4),
                "the isolated vertex was kept"
            );
        }
    }
}

/// Beyond f32's precision a sliver's UVs may collapse (ADR-0320), but the output stays well formed.
#[test]
fn extreme_meshes_stay_well_formed() {
    let cases: &[Case<'_>] = &[
        (
            "sliver",
            &[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.5, 1e-30, 0.0]],
            &[0, 1, 2],
        ),
        (
            "huge and tiny",
            &[
                [0.0, 0.0, 0.0],
                [3e38, 0.0, 0.0],
                [0.0, 3e38, 0.0],
                [1e-38, 0.0, 1.0],
                [0.0, 1e-38, 1.0],
                [0.0, 0.0, 1.0],
            ],
            &[0, 1, 2, 5, 3, 4],
        ),
    ];
    for (name, p, i) in cases {
        let out = try_unwrap(p, i).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_structural(i, &out);
    }
}

/// A coordinate on a small grid, so soups share vertices and edges and hit degenerate cases.
fn grid_coordinate() -> impl Strategy<Value = f32> + Clone {
    (-3i8..=3).prop_map(|v| f32::from(v) * 0.5)
}

/// Any finite coordinate, with the extremes and signed zero over-represented.
fn extreme_coordinate() -> impl Strategy<Value = f32> + Clone {
    prop_oneof![
        4 => grid_coordinate(),
        1 => any::<f32>().prop_filter("finite", |v| v.is_finite()),
        1 => prop_oneof![Just(1e-30f32), Just(-1e30), Just(3e38), Just(-0.0)],
    ]
}

fn soup(
    coordinate: impl Strategy<Value = f32> + Clone,
) -> impl Strategy<Value = (Vec<[f32; 3]>, Vec<u32>)> {
    prop::collection::vec([coordinate.clone(), coordinate.clone(), coordinate], 1..24)
        .prop_flat_map(|p| {
            let n = p.len() as u32;
            let triangles = prop::collection::vec([0..n, 0..n, 0..n], 0..40);
            (Just(p), triangles.prop_map(|t| t.concat()))
        })
}

proptest! {
    #[test]
    fn random_soups_unwrap_validly_or_are_refused((positions, indices) in soup(grid_coordinate())) {
        match unwrap_at(&positions, &indices, SOUP_SETTINGS) {
            Ok(out) => assert_valid(&positions, &indices, &out),
            Err(e) => prop_assert!(matches!(e, UnwrapError::DoesNotFit { .. }), "{e}"),
        }
    }

    #[test]
    fn extreme_soups_stay_well_formed((positions, indices) in soup(extreme_coordinate())) {
        match unwrap_at(&positions, &indices, SOUP_SETTINGS) {
            Ok(out) => assert_structural(&indices, &out),
            Err(e) => prop_assert!(matches!(e, UnwrapError::DoesNotFit { .. }), "{e}"),
        }
    }

    #[test]
    fn random_index_soups_never_panic(
        positions in prop::collection::vec(any::<[f32; 3]>(), 0..16),
        indices in prop::collection::vec(any::<u32>(), 0..30),
    ) {
        let _ = try_unwrap(&positions, &indices);
    }
}
