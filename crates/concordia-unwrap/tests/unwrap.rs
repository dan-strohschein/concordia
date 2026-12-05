//! The unwrapper on the M15 corpus: validity, determinism, the stretch bars and the output contract.

use std::num::NonZeroUsize;

use concordia_core::jobs::JobSystem;
use concordia_unwrap::corpus::{Corpus, CorpusMesh};
use concordia_unwrap::{
    MetricSettings, UnwrapInput, UnwrapSettings, Unwrapped, UvMesh, measure, unwrap, uv_hash,
};

/// Corpus entries small enough for a debug-build test.
const SMALL: &[&str] = &[
    "obj_rock",
    "obj_torus",
    "one_triangle",
    "plane_grid",
    "open_cylinder",
    "non_manifold_edge",
    "zero_area_triangles",
];

fn load(name: &str) -> CorpusMesh {
    Corpus::workspace()
        .load(name)
        .unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn run(mesh: &CorpusMesh, threads: usize) -> Unwrapped {
    let jobs = JobSystem::new(NonZeroUsize::new(threads).unwrap()).unwrap();
    let input = UnwrapInput {
        positions: &mesh.positions,
        indices: &mesh.indices,
    };
    unwrap(&input, &UnwrapSettings::default(), &jobs)
        .unwrap_or_else(|e| panic!("{}: {e}", mesh.name))
}

/// The output's positions, through `xref`.
fn positions(mesh: &CorpusMesh, out: &Unwrapped) -> Vec<[f32; 3]> {
    out.xref
        .iter()
        .map(|&s| mesh.positions[s as usize])
        .collect()
}

#[test]
fn unwrap_is_identical_across_thread_counts() {
    for name in SMALL {
        let mesh = load(name);
        let hashes: Vec<[u8; 32]> = [1, 2, 8]
            .iter()
            .map(|&t| {
                let o = run(&mesh, t);
                uv_hash(&o.uvs, &o.indices)
            })
            .collect();
        assert!(
            hashes.windows(2).all(|w| w[0] == w[1]),
            "{name}: hashes differ across 1/2/8 threads"
        );
    }
}

#[test]
fn unwrap_has_no_flips_or_overlaps() {
    for name in SMALL {
        let mesh = load(name);
        let out = run(&mesh, 2);
        let p = positions(&mesh, &out);
        let m = measure(
            &UvMesh {
                positions: &p,
                indices: &out.indices,
                uvs: &out.uvs,
            },
            &MetricSettings::default(),
        )
        .unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(
            (m.flips, m.overlaps, m.out_of_unit_square),
            (0, 0, 0),
            "{name}: {m:?}"
        );
    }
}

#[test]
fn output_keeps_the_source_triangles() {
    for name in SMALL {
        let mesh = load(name);
        let out = run(&mesh, 1);
        assert_eq!(out.indices.len(), mesh.indices.len(), "{name}");
        assert_eq!(out.uvs.len(), out.xref.len(), "{name}");
        for (k, &i) in out.indices.iter().enumerate() {
            assert_eq!(out.xref[i as usize], mesh.indices[k], "{name}: corner {k}");
        }
    }
}

#[test]
fn bad_input_is_refused_not_panicked() {
    let jobs = JobSystem::new(NonZeroUsize::MIN).unwrap();
    let input = UnwrapInput {
        positions: &[[0.0; 3]],
        indices: &[0, 0, 1],
    };
    assert!(unwrap(&input, &UnwrapSettings::default(), &jobs).is_err());
}

/// BLAKE3 of `obj_rock`'s unwrap (UVs and indices) with the default settings, pinned on Linux x86-64.
const OBJ_ROCK_HASH: &str = "4353c6963d8f734345ddc7155c34e7d80eef6307231b77486221457ee43c6f3a";

#[test]
fn unwrap_output_hash_is_pinned() {
    let out = run(&load("obj_rock"), 2);
    let hash: String = uv_hash(&out.uvs, &out.indices)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    assert_eq!(hash, OBJ_ROCK_HASH);
}
