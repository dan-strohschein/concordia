//! The hole-filling packer (M15 15.1b) on the corpus: utilisation against 15.1a's and determinism.

use std::num::NonZeroUsize;

use concordia_core::jobs::JobSystem;
use concordia_unwrap::corpus::{Corpus, CorpusError, CorpusMesh};
use concordia_unwrap::{
    MetricSettings, UnwrapInput, UnwrapSettings, Unwrapped, UvMesh, measure, unwrap, uv_hash,
};

/// 15.1a's utilisation per corpus mesh (its `unwrap_report`, printed to 3 decimals), less half the last digit.
const UTILISATION_15_1A: &[(&str, f64)] = &[
    ("obj_rock", 0.641 - 0.0005),
    ("obj_torus", 0.604 - 0.0005),
    ("gen_sdf_rock", 0.703 - 0.0005),
    ("canyon_tile", 0.792 - 0.0005),
    ("fox", 0.657 - 0.0005),
    ("flight_helmet", 0.684 - 0.0005),
    ("boom_box", 0.786 - 0.0005),
    ("lamplighter", 0.925 - 0.0005),
    ("one_triangle", 0.254 - 0.0005),
    ("plane_grid", 1.000 - 0.0005),
    ("open_cylinder", 0.786 - 0.0005),
    ("non_manifold_edge", 0.750 - 0.0005),
    ("zero_area_triangles", 0.990 - 0.0005),
];

/// FlightHelmet's utilisation target (xatlas reaches 0.894; 15.1a reached 0.684).
const FLIGHT_HELMET_TARGET: f64 = 0.80;

/// Meshes with holes and many charts, small enough for a debug-build determinism check.
const DETERMINISM: &[&str] = &["obj_rock", "obj_torus", "fox", "boom_box", "lamplighter"];

fn run(mesh: &CorpusMesh, threads: usize) -> Unwrapped {
    let jobs = JobSystem::new(NonZeroUsize::new(threads).unwrap()).unwrap();
    let input = UnwrapInput {
        positions: &mesh.positions,
        indices: &mesh.indices,
    };
    unwrap(&input, &UnwrapSettings::default(), &jobs)
        .unwrap_or_else(|e| panic!("{}: {e}", mesh.name))
}

/// The corpus mesh `name`, or `None` (with a note) when its source file isn't downloaded.
fn load(name: &str) -> Option<CorpusMesh> {
    match Corpus::workspace().load(name) {
        Ok(mesh) => Some(mesh),
        Err(CorpusError::Missing { name, path, hint }) => {
            eprintln!("skipping {name}: {} is missing ({hint})", path.display());
            None
        }
        Err(e) => panic!("{e}"),
    }
}

/// The utilisation of `mesh`'s unwrap at the default settings.
fn utilisation(mesh: &CorpusMesh) -> f64 {
    let out = run(mesh, 8);
    let positions: Vec<[f32; 3]> = out
        .xref
        .iter()
        .map(|&s| mesh.positions[s as usize])
        .collect();
    measure(
        &UvMesh {
            positions: &positions,
            indices: &out.indices,
            uvs: &out.uvs,
        },
        &MetricSettings::default(),
    )
    .unwrap_or_else(|e| panic!("{}: {e}", mesh.name))
    .utilisation
}

#[test]
fn utilisation_does_not_regress() {
    let mut worse = Vec::new();
    for &(name, before) in UTILISATION_15_1A {
        let Some(mesh) = load(name) else { continue };
        let now = utilisation(&mesh);
        eprintln!(
            "{name}: utilisation {now:.4} (15.1a {:.3})",
            before + 0.0005
        );
        if now < before {
            worse.push(format!("{name}: {now:.4} < 15.1a's {:.3}", before + 0.0005));
        }
    }
    assert!(worse.is_empty(), "utilisation regressed: {worse:#?}");
}

#[test]
fn flight_helmet_utilisation_improves() {
    let Some(mesh) = load("flight_helmet") else {
        return;
    };
    let now = utilisation(&mesh);
    assert!(
        now >= FLIGHT_HELMET_TARGET,
        "flight_helmet: utilisation {now:.4} under the {FLIGHT_HELMET_TARGET} target"
    );
}

#[test]
fn packing_is_identical_across_thread_counts() {
    for name in DETERMINISM {
        let Some(mesh) = load(name) else { continue };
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
