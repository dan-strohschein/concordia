//! The unwrapper on the M15 corpus: validity, determinism, the stretch bars and the output contract.

use std::num::NonZeroUsize;

use concordia_core::jobs::JobSystem;
use concordia_unwrap::corpus::{Corpus, CorpusMesh};
use concordia_unwrap::{
    MetricSettings, UnwrapInput, UnwrapSettings, Unwrapped, UvMesh, measure, remap, unwrap, uv_hash,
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
fn split_vertices_carry_every_stream() {
    let mesh = load("obj_torus");
    let out = run(&mesh, 1);
    assert!(
        out.xref.len() > mesh.positions.len(),
        "the torus must split"
    );
    let n = mesh.positions.len();
    let normals: Vec<[f32; 3]> = (0..n).map(|i| [i as f32, 0.5, -1.0]).collect();
    let colours: Vec<[u8; 4]> = (0..n).map(|i| [(i % 251) as u8, 1, 2, 255]).collect();
    let joints: Vec<[u16; 4]> = (0..n).map(|i| [i as u16, 0, 1, 2]).collect();
    let weights: Vec<[f32; 4]> = (0..n)
        .map(|i| [1.0 / (i + 1) as f32, 0.0, 0.0, 0.0])
        .collect();
    let remapped_normals = remap(&out.xref, &normals).unwrap();
    let remapped_colours = remap(&out.xref, &colours).unwrap();
    let remapped_joints = remap(&out.xref, &joints).unwrap();
    let remapped_weights = remap(&out.xref, &weights).unwrap();
    for (new, &source) in out.xref.iter().enumerate() {
        let s = source as usize;
        assert_eq!(remapped_normals[new], normals[s]);
        assert_eq!(remapped_colours[new], colours[s]);
        assert_eq!(remapped_joints[new], joints[s]);
        assert_eq!(remapped_weights[new], weights[s]);
    }
    // Every corner sees the same stream values as before the split.
    for (k, &i) in out.indices.iter().enumerate() {
        assert_eq!(
            remapped_normals[i as usize],
            normals[mesh.indices[k] as usize]
        );
    }
    let short = &normals[..n - 1];
    let e = remap(&out.xref, short).unwrap_err();
    assert!(e.to_string().starts_with("xref["), "{e}");
}

/// BLAKE3 of the unwraps (UVs and indices) with the default settings, pinned on Linux x86-64 (re-pinned by 15.1d's
/// direct LSCM solve, hull-fill tie slack and flat-face split, `ALGORITHM_VERSION` 4).
const PINNED: &[(&str, &str)] = &[
    (
        "obj_rock",
        "c33d3a1f48d60d61cd49ec26d25bd60d25933a667f36e322aee2d5487621ffe5",
    ),
    (
        "obj_torus",
        "63eca7fd62faf64e4ec1063f34852bfc072bd300d95768637dd13ef50d843d19",
    ),
    (
        "open_cylinder",
        "872baa83bfe27f4a1ebbdbd1fdd36a929fa42aafe2a6730507a011019b4f689a",
    ),
    (
        "non_manifold_edge",
        "d228f6787102cf143cbc5a293c06c0189793e5b770c71a6a3c29fbdb9fef1a1a",
    ),
    (
        "zero_area_triangles",
        "cf0c64f28f15ca6f601e9d13372fd3b5ab3e60718ddc58c4811575ada01cbec5",
    ),
];

#[test]
fn unwrap_output_hash_is_pinned() {
    let mut wrong = Vec::new();
    for (name, want) in PINNED {
        let out = run(&load(name), 2);
        let hash: String = uv_hash(&out.uvs, &out.indices)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        if hash != *want {
            wrong.push(format!("{name}: {hash}"));
        }
    }
    assert!(wrong.is_empty(), "hashes moved: {wrong:#?}");
}
