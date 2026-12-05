//! The packer measured alone on the corpus: unwraps with merging off, so 15.1b's no-regression floors judge the packer
//! and not 15.1c's trade of density for fewer charts (the merged pipeline is held to plan R4's bars in `tests/bars.rs`
//! and `tests/charts.rs`).

use std::num::NonZeroUsize;

use concordia_core::jobs::JobSystem;

use crate::corpus::{Corpus, CorpusError, CorpusMesh};
use crate::input::{TUNING, Tuning, UnwrapInput, UnwrapSettings};
use crate::metrics::{MetricSettings, UvMesh, measure};
use crate::unwrap::unwrap_tuned;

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

/// The unwrapper's tuning with merging off.
const UNMERGED: Tuning = Tuning {
    merge_max_faces: 0,
    ..TUNING
};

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

/// The utilisation of `mesh`'s unmerged unwrap at the default settings.
fn unmerged_utilisation(mesh: &CorpusMesh) -> f64 {
    let jobs = JobSystem::new(NonZeroUsize::new(8).unwrap()).unwrap();
    let input = UnwrapInput {
        positions: &mesh.positions,
        indices: &mesh.indices,
    };
    let (out, _) = unwrap_tuned(&input, &UnwrapSettings::default(), &jobs, &UNMERGED)
        .unwrap_or_else(|e| panic!("{}: {e}", mesh.name));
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
        let now = unmerged_utilisation(&mesh);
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
