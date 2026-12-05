//! Charts and seams (M15 15.1c): chart merging and smoother split borders on every corpus mesh,
//! against 15.1a's counts and seams and xatlas's chart counts (plan R4: within 1.5×).

use std::num::NonZeroUsize;

use concordia_core::jobs::JobSystem;
use concordia_unwrap::corpus::{Corpus, CorpusError};
use concordia_unwrap::{
    MetricSettings, UnwrapInput, UnwrapSettings, UvMesh, UvMetrics, measure, unwrap,
};

/// 15.1a's charts and normalised seam length per mesh (before merging), from `measure`, seams rounded up.
const BEFORE: &[(&str, u32, f64)] = &[
    ("obj_rock", 26, 9.142142),
    ("obj_torus", 22, 8.725092),
    ("gen_sdf_rock", 848, 45.517251),
    ("canyon_tile", 107, 18.743115),
    ("fox", 97, 24.671813),
    ("flight_helmet", 2861, 100.968746),
    ("boom_box", 152, 16.051988),
    ("lamplighter", 120, 21.682673),
    ("one_triangle", 1, 0.0),
    ("plane_grid", 1, 0.0),
    ("open_cylinder", 4, 2.258573),
    ("non_manifold_edge", 3, 0.577351),
    ("zero_area_triangles", 3, 0.25),
];

/// xatlas f700c779's chart counts (spike 15.0b, `measure` at 1024², padding 2).
const XATLAS: &[(&str, u32)] = &[
    ("obj_rock", 14),
    ("obj_torus", 14),
    ("gen_sdf_rock", 904),
    ("canyon_tile", 28),
    ("fox", 70),
    ("flight_helmet", 3536),
    ("boom_box", 117),
    ("lamplighter", 120),
    ("one_triangle", 1),
    ("plane_grid", 1),
    ("open_cylinder", 4),
    ("non_manifold_edge", 3),
    ("zero_area_triangles", 3),
];

/// Surface-nets meshes, whose slivers get the looser L∞ bar.
const SURFACE_NETS: &[&str] = &["gen_sdf_rock"];

/// Meshes exempt from the utilisation bar (one triangle in its padded box can't reach it).
const UTILISATION_EXEMPT: &[&str] = &["one_triangle"];

/// Every corpus mesh present, unwrapped with the default settings and measured.
fn measured() -> Vec<(&'static str, UvMetrics)> {
    let jobs = JobSystem::new(NonZeroUsize::new(8).unwrap()).unwrap();
    let mut all = Vec::new();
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
        eprintln!("{}: {m:?}", mesh.name);
        all.push((mesh.name, m));
    }
    all
}

/// The pinned value for `name` in a table.
fn pinned<T: Copy>(table: &[(&str, T)], name: &str) -> T {
    table
        .iter()
        .find(|(n, _)| *n == name)
        .unwrap_or_else(|| panic!("{name}: not pinned"))
        .1
}

/// 15.1a's (charts, normalised seams) for `name`.
fn before(name: &str) -> (u32, f64) {
    let (_, charts, seams) = BEFORE
        .iter()
        .find(|(n, _, _)| *n == name)
        .unwrap_or_else(|| panic!("{name}: no 15.1a record"));
    (*charts, *seams)
}

/// The R4 bars a mesh misses, as text (empty when it meets them all).
fn bars_missed(name: &str, m: &UvMetrics) -> Vec<String> {
    let linf_bar = if SURFACE_NETS.contains(&name) {
        3.0
    } else {
        2.0
    };
    let mut missed = Vec::new();
    if (m.flips, m.overlaps, m.out_of_unit_square) != (0, 0, 0) {
        missed.push("flips/overlaps/outside".to_owned());
    }
    if m.l2_stretch > 1.10 {
        missed.push(format!("L2 {}", m.l2_stretch));
    }
    if m.linf_stretch > linf_bar {
        missed.push(format!("L∞ {} > {linf_bar}", m.linf_stretch));
    }
    if !UTILISATION_EXEMPT.contains(&name) && m.utilisation < 0.60 {
        missed.push(format!("utilisation {}", m.utilisation));
    }
    missed
}

#[test]
fn merging_reduces_charts_without_breaking_bars() {
    let mut failures = Vec::new();
    for (name, m) in measured() {
        let (charts_before, _) = before(name);
        let xatlas = pinned(XATLAS, name);
        if m.charts > charts_before {
            failures.push(format!(
                "{name}: {} charts, 15.1a had {charts_before}",
                m.charts
            ));
        }
        if charts_before > xatlas && m.charts >= charts_before {
            failures.push(format!(
                "{name}: still {} charts (15.1a {charts_before}, xatlas {xatlas})",
                m.charts
            ));
        }
        for bar in bars_missed(name, &m) {
            failures.push(format!("{name}: {bar}"));
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
fn chart_counts_are_within_one_and_a_half_xatlas() {
    let mut failures = Vec::new();
    for (name, m) in measured() {
        let xatlas = pinned(XATLAS, name);
        if f64::from(m.charts) > 1.5 * f64::from(xatlas) {
            failures.push(format!(
                "{name}: {} charts > 1.5 × xatlas's {xatlas}",
                m.charts
            ));
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
fn seam_length_does_not_grow() {
    let mut failures = Vec::new();
    for (name, m) in measured() {
        let (_, seams_before) = before(name);
        if m.seam_length_normalised > seams_before {
            failures.push(format!(
                "{name}: seams {} > 15.1a's {seams_before}",
                m.seam_length_normalised
            ));
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}
