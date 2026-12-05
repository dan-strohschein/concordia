//! Every corpus mesh against the M15 quality bars (plan R4), measured with `metrics::measure`.

use std::num::NonZeroUsize;

use concordia_core::jobs::JobSystem;
use concordia_unwrap::corpus::{Corpus, CorpusError};
use concordia_unwrap::{MetricSettings, UnwrapInput, UnwrapSettings, UvMesh, measure, unwrap};

/// Surface-nets meshes, whose slivers get the looser L∞ bar.
const SURFACE_NETS: &[&str] = &["gen_sdf_rock"];

/// Meshes exempt from the utilisation bar (one triangle in its padded box can't reach it).
const UTILISATION_EXEMPT: &[&str] = &["one_triangle"];

#[test]
fn reference_meshes_meet_the_stretch_bars() {
    let jobs = JobSystem::new(NonZeroUsize::new(8).unwrap()).unwrap();
    let mut failures = Vec::new();
    for result in Corpus::workspace().load_all() {
        let mesh = match result {
            Ok(mesh) => mesh,
            Err(CorpusError::Missing { name, path, hint }) => {
                eprintln!("skipping {name}: {} is missing ({hint})", path.display());
                continue;
            }
            Err(e) => panic!("{e}"),
        };
        let input = UnwrapInput {
            positions: &mesh.positions,
            indices: &mesh.indices,
        };
        let out = unwrap(&input, &UnwrapSettings::default(), &jobs)
            .unwrap_or_else(|e| panic!("{}: {e}", mesh.name));
        let positions: Vec<[f32; 3]> = out
            .xref
            .iter()
            .map(|&s| mesh.positions[s as usize])
            .collect();
        let m = measure(
            &UvMesh {
                positions: &positions,
                indices: &out.indices,
                uvs: &out.uvs,
            },
            &MetricSettings::default(),
        )
        .unwrap_or_else(|e| panic!("{}: {e}", mesh.name));
        let linf_bar = if SURFACE_NETS.contains(&mesh.name) {
            3.0
        } else {
            2.0
        };
        let util_ok = UTILISATION_EXEMPT.contains(&mesh.name) || m.utilisation >= 0.60;
        let ok = m.flips == 0
            && m.overlaps == 0
            && m.out_of_unit_square == 0
            && m.l2_stretch <= 1.10
            && m.linf_stretch <= linf_bar
            && util_ok;
        eprintln!("{}: {m:?}", mesh.name);
        if !ok {
            failures.push(format!("{}: {m:?}", mesh.name));
        }
    }
    assert!(failures.is_empty(), "bars missed: {failures:#?}");
}
