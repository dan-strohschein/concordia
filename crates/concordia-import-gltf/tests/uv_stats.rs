//! `AssetDb::uv_stats` (M15 15.4b): UV metrics per mesh part and set, and the warnings an agent
//! can act on. The models are written here, plus the Khronos BoomBox.

mod common;

use std::path::Path;

use common::Project;
use concordia_assets::{AssetError, AssetRef, ImportReport, MeshUvs, UvSet, UvSetStats, UvWarning};
use concordia_reflect::TypeRegistry;
use concordia_uv_metrics::{MetricSettings, UvMesh, measure};
use serde_json::{Value, json};

/// A 1×1 white PNG.
const PNG: &str =
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAAC0lEQVR4nGP4DwQACfsD/fteaysAAAAASUVORK5CYII=";

/// Material 0 reads `uv0`, material 1 reads `uv1` (both on the base colour texture).
const READS_UV0: usize = 0;
const READS_UV1: usize = 1;

/// One glTF mesh with one primitive.
struct Prim {
    name: &'static str,
    positions: Vec<[f32; 3]>,
    uv0: Option<Vec<[f32; 2]>>,
    uv1: Option<Vec<[f32; 2]>>,
    indices: Vec<u16>,
    material: usize,
}

const QUAD: [[f32; 3]; 4] = [
    [0.0, 0.0, 0.0],
    [1.0, 0.0, 0.0],
    [1.0, 1.0, 0.0],
    [0.0, 1.0, 0.0],
];

/// A unit quad with `uv0` = its xy, and `uv1` = a half-size copy when asked.
fn quad(name: &'static str, uv1: bool, material: usize) -> Prim {
    let xy: Vec<[f32; 2]> = QUAD.iter().map(|p| [p[0], p[1]]).collect();
    Prim {
        name,
        positions: QUAD.to_vec(),
        uv0: Some(xy.clone()),
        uv1: uv1.then(|| {
            xy.iter()
                .map(|[u, v]| [0.25 + u / 2.0, 0.25 + v / 2.0])
                .collect()
        }),
        indices: vec![0, 1, 2, 0, 2, 3],
        material,
    }
}

/// Two triangles a metre apart with the same UVs.
fn overlapping() -> Prim {
    let tri = [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]];
    let positions = (0..2)
        .flat_map(|z| tri.map(|[x, y]| [x, y, z as f32]))
        .collect();
    Prim {
        name: "Overlap",
        positions,
        uv0: Some([tri, tri].concat()),
        uv1: None,
        indices: (0..6).collect(),
        material: READS_UV0,
    }
}

/// The overlapping triangles with disjoint half-size `uv0`s and the overlapping UVs as `uv1`.
fn overlapping_uv1() -> Prim {
    let o = overlapping();
    let half = |dx: f32| [[dx, 0.0], [dx + 0.5, 0.0], [dx, 0.5]];
    Prim {
        name: "Uv1Overlap",
        uv1: o.uv0.clone(),
        uv0: Some([half(0.0), half(0.5)].concat()),
        ..o
    }
}

/// A quad without `TEXCOORD_0`.
fn no_uvs() -> Prim {
    Prim {
        uv0: None,
        ..quad("NoUvs", false, READS_UV0)
    }
}

/// Appends `bytes` as a buffer view and accessor; returns the accessor index.
fn push(
    buffer: &mut Vec<u8>,
    views: &mut Vec<Value>,
    accessors: &mut Vec<Value>,
    bytes: Vec<u8>,
    accessor: Value,
) -> usize {
    views.push(json!({"buffer": 0, "byteOffset": buffer.len(), "byteLength": bytes.len()}));
    buffer.extend(bytes);
    buffer.resize(buffer.len().next_multiple_of(4), 0);
    let mut accessor = accessor;
    accessor["bufferView"] = json!(views.len() - 1);
    accessors.push(accessor);
    accessors.len() - 1
}

fn floats<const N: usize>(values: &[[f32; N]]) -> Vec<u8> {
    values
        .iter()
        .flatten()
        .flat_map(|f| f.to_le_bytes())
        .collect()
}

fn uv_accessor(
    buffer: &mut Vec<u8>,
    views: &mut Vec<Value>,
    accessors: &mut Vec<Value>,
    uvs: &[[f32; 2]],
) -> usize {
    let accessor = json!({"componentType": 5126, "count": uvs.len(), "type": "VEC2"});
    push(buffer, views, accessors, floats(uvs), accessor)
}

/// A glTF file with a mesh and a node per primitive.
fn gltf(prims: &[Prim]) -> String {
    use base64::Engine;
    let (mut buffer, mut views, mut accessors) = (Vec::new(), Vec::new(), Vec::new());
    let mut meshes = Vec::new();
    for p in prims {
        let (mut min, mut max) = ([f32::MAX; 3], [f32::MIN; 3]);
        for v in &p.positions {
            for i in 0..3 {
                (min[i], max[i]) = (min[i].min(v[i]), max[i].max(v[i]));
            }
        }
        let position = json!({"componentType": 5126, "count": p.positions.len(), "type": "VEC3", "min": min, "max": max});
        let mut attributes = json!({"POSITION": push(&mut buffer, &mut views, &mut accessors, floats(&p.positions), position)});
        if let Some(uv0) = &p.uv0 {
            attributes["TEXCOORD_0"] =
                json!(uv_accessor(&mut buffer, &mut views, &mut accessors, uv0));
        }
        if let Some(uv1) = &p.uv1 {
            attributes["TEXCOORD_1"] =
                json!(uv_accessor(&mut buffer, &mut views, &mut accessors, uv1));
        }
        let index_bytes = p.indices.iter().flat_map(|i| i.to_le_bytes()).collect();
        let index = json!({"componentType": 5123, "count": p.indices.len(), "type": "SCALAR"});
        let indices = push(&mut buffer, &mut views, &mut accessors, index_bytes, index);
        meshes.push(json!({"name": p.name, "primitives": [{"attributes": attributes, "indices": indices, "material": p.material}]}));
    }
    let data = base64::engine::general_purpose::STANDARD.encode(&buffer);
    let nodes: Vec<Value> = prims
        .iter()
        .enumerate()
        .map(|(i, p)| json!({"name": p.name, "mesh": i}))
        .collect();
    json!({
        "asset": {"version": "2.0"},
        "buffers": [{"byteLength": buffer.len(), "uri": format!("data:application/octet-stream;base64,{data}")}],
        "bufferViews": views,
        "accessors": accessors,
        "images": [{"uri": format!("data:image/png;base64,{PNG}")}],
        "textures": [{"source": 0}],
        "materials": [
            {"name": "reads_uv0", "pbrMetallicRoughness": {"baseColorTexture": {"index": 0}}},
            {"name": "reads_uv1", "pbrMetallicRoughness": {"baseColorTexture": {"index": 0, "texCoord": 1}}}
        ],
        "meshes": meshes,
        "nodes": nodes,
        "scenes": [{"nodes": (0..prims.len()).collect::<Vec<_>>()}],
        "scene": 0
    })
    .to_string()
}

fn import(p: &mut Project, prims: &[Prim]) -> ImportReport {
    std::fs::write(p.dir.path().join("uvs.gltf"), gltf(prims)).unwrap();
    p.db.import(Path::new("uvs.gltf")).unwrap()
}

/// The types a model's prefab holds.
fn registry() -> TypeRegistry {
    let mut registry = TypeRegistry::new();
    concordia_scene::builtin::register(&mut registry).unwrap();
    concordia_assets::register_types(&mut registry).unwrap();
    registry
}

fn whole(report: &ImportReport) -> AssetRef {
    format!("asset:{}", report.id).parse().unwrap()
}

fn stats(p: &mut Project, report: &ImportReport) -> Vec<MeshUvs> {
    p.db.uv_stats(&whole(report), &registry()).unwrap()
}

fn part<'a>(stats: &'a [MeshUvs], sub: &str) -> &'a MeshUvs {
    stats
        .iter()
        .find(|s| s.sub_asset == sub)
        .unwrap_or_else(|| panic!("no {sub} in {stats:?}"))
}

/// The metrics `measure` gives for one set of a loaded mesh (default imports generate nothing).
fn measured(positions: &[[f32; 3]], indices: &[u32], uvs: &[[f32; 2]]) -> UvSetStats {
    let mesh = UvMesh {
        positions,
        indices,
        uvs,
    };
    let m = measure(&mesh, &MetricSettings::default()).unwrap();
    // Field by field (not `from_metrics`), so a swapped field shows.
    UvSetStats {
        l2_stretch: m.l2_stretch,
        linf_stretch: m.linf_stretch,
        flips: m.flips,
        overlaps: m.overlaps,
        charts: m.charts,
        utilisation: m.utilisation,
        seam_length: m.seam_length,
        seam_length_normalised: m.seam_length_normalised,
        out_of_unit_square: m.out_of_unit_square,
        generated: None,
    }
}

/// Each part's entry matches its mesh's counts and `measure` on each set.
fn check_against_measure(p: &mut Project, report: &ImportReport, stats: &[MeshUvs]) {
    let subs: Vec<&str> = report
        .sub_assets
        .keys()
        .filter(|k| k.starts_with("mesh/"))
        .map(String::as_str)
        .collect();
    let listed: Vec<&str> = stats.iter().map(|s| s.sub_asset.as_str()).collect();
    assert_eq!(listed, subs, "every mesh part, in sub-asset order");
    for s in stats {
        let mesh = p.db.load_mesh(&Project::sub(report, &s.sub_asset)).unwrap();
        assert_eq!(s.vertices as usize, mesh.positions.len(), "{}", s.sub_asset);
        assert_eq!(
            s.triangles as usize,
            mesh.indices.len() / 3,
            "{}",
            s.sub_asset
        );
        assert_eq!(
            s.uv0,
            measured(&mesh.positions, &mesh.indices, &mesh.uv0),
            "{}",
            s.sub_asset
        );
        let uv1 =
            (!mesh.uv1.is_empty()).then(|| measured(&mesh.positions, &mesh.indices, &mesh.uv1));
        assert_eq!(s.uv1, uv1, "{}", s.sub_asset);
    }
}

fn codes(s: &MeshUvs) -> Vec<(&str, UvSet)> {
    s.warnings
        .iter()
        .map(|w| (w.code.as_str(), w.set))
        .collect()
}

#[test]
fn uv_stats_reports_the_metrics_per_part() {
    let mut p = Project::new();
    let report = import(
        &mut p,
        &[
            quad("Plain", false, READS_UV0),
            quad("TwoSets", true, READS_UV0),
        ],
    );
    let stats = stats(&mut p, &report);
    check_against_measure(&mut p, &report, &stats);

    let plain = part(&stats, "mesh/Plain/0");
    assert_eq!((plain.vertices, plain.triangles), (4, 2));
    assert_eq!(plain.uv1, None, "no TEXCOORD_1: uv1 is null");
    let uv0 = &plain.uv0;
    assert_eq!(
        (uv0.flips, uv0.overlaps, uv0.charts, uv0.out_of_unit_square),
        (0, 0, 1, 0)
    );
    assert!(
        (uv0.l2_stretch - 1.0).abs() < 1e-9 && (uv0.linf_stretch - 1.0).abs() < 1e-9,
        "{uv0:?}"
    );
    assert!(plain.warnings.is_empty(), "{:?}", plain.warnings);

    let two = part(&stats, "mesh/TwoSets/0");
    let uv1 = two.uv1.as_ref().expect("TEXCOORD_1 is measured");
    assert_eq!((uv1.charts, uv1.flips, uv1.overlaps), (1, 0, 0));
    assert!(
        uv1.utilisation < two.uv0.utilisation,
        "the half-size uv1 uses less of the square"
    );
    assert!(two.warnings.is_empty(), "{:?}", two.warnings);

    // One sub-asset: only its entry.
    let one: AssetRef = format!("asset:{}#mesh/TwoSets/0", report.id)
        .parse()
        .unwrap();
    let only = p.db.uv_stats(&one, &registry()).unwrap();
    assert_eq!(only, std::slice::from_ref(two));

    // A Khronos model with a known uv0.
    let boom = p.sample("BoomBox", "glTF-Binary", "BoomBox.glb");
    let stats = p.db.uv_stats(&whole(&boom), &registry()).unwrap();
    assert!(!stats.is_empty());
    check_against_measure(&mut p, &boom, &stats);
    let uv0 = &stats[0].uv0;
    assert!(
        uv0.l2_stretch != uv0.linf_stretch && uv0.seam_length != uv0.seam_length_normalised,
        "distinct values, so a swapped field can't pass: {uv0:?}"
    );
    assert!(stats.iter().all(|s| s.uv1.is_none()));
}

#[test]
fn uv_stats_warns_when_a_slot_reads_a_missing_uv1() {
    let mut p = Project::new();
    let report = import(
        &mut p,
        &[
            quad("ReadsMissing", false, READS_UV1),
            quad("ReadsPresent", true, READS_UV1),
            quad("ReadsUv0", false, READS_UV0),
        ],
    );
    let stats = stats(&mut p, &report);
    let missing = part(&stats, "mesh/ReadsMissing/0");
    assert_eq!(
        codes(missing),
        [(UvWarning::UV1_MISSING_BUT_READ, UvSet::Uv1)]
    );
    let message = &missing.warnings[0].message;
    for needle in ["material/reads_uv1", "base_color_uv", "uv0"] {
        assert!(message.contains(needle), "{needle} in {message}");
    }
    assert!(part(&stats, "mesh/ReadsPresent/0").warnings.is_empty());
    assert!(part(&stats, "mesh/ReadsUv0/0").warnings.is_empty());
}

#[test]
fn uv_stats_flags_overlapping_and_zero_uvs() {
    let mut p = Project::new();
    let report = import(
        &mut p,
        &[overlapping(), no_uvs(), quad("Clean", false, READS_UV0)],
    );
    let stats = stats(&mut p, &report);
    let overlap = part(&stats, "mesh/Overlap/0");
    assert_eq!(overlap.uv0.overlaps, 1);
    assert_eq!(codes(overlap), [(UvWarning::UVS_OVERLAP, UvSet::Uv0)]);
    assert!(
        overlap.warnings[0].message.contains("bak"),
        "{:?}",
        overlap.warnings
    );
    let zero = part(&stats, "mesh/NoUvs/0");
    assert_eq!(codes(zero), [(UvWarning::UVS_ALL_ZERO, UvSet::Uv0)]);
    assert!(part(&stats, "mesh/Clean/0").warnings.is_empty());
}

#[test]
fn uv_stats_flags_the_second_set_and_orders_warnings() {
    let mut p = Project::new();
    let zero_uv1 = Prim {
        uv1: Some(vec![[0.0, 0.0]; 4]),
        ..quad("Uv1Zero", false, READS_UV0)
    };
    let reads_missing = Prim {
        name: "ReadsMissingOverlap",
        material: READS_UV1,
        ..overlapping()
    };
    let report = import(&mut p, &[overlapping_uv1(), zero_uv1, reads_missing]);
    let stats = stats(&mut p, &report);
    let uv1 = part(&stats, "mesh/Uv1Overlap/0");
    assert_eq!(uv1.uv0.overlaps, 0, "{:?}", uv1.uv0);
    assert_eq!(codes(uv1), [(UvWarning::UVS_OVERLAP, UvSet::Uv1)]);
    assert!(
        uv1.warnings[0].message.contains("in uv1"),
        "{:?}",
        uv1.warnings
    );
    let zero = part(&stats, "mesh/Uv1Zero/0");
    assert_eq!(codes(zero), [(UvWarning::UVS_ALL_ZERO, UvSet::Uv1)]);
    assert_eq!(
        codes(part(&stats, "mesh/ReadsMissingOverlap/0")),
        [
            (UvWarning::UV1_MISSING_BUT_READ, UvSet::Uv1),
            (UvWarning::UVS_OVERLAP, UvSet::Uv0)
        ],
        "material warnings first, then the sets'"
    );
}

#[test]
fn uv_stats_refuses_what_is_not_a_mesh_of_an_asset() {
    let mut p = Project::new();
    let report = import(&mut p, &[quad("Plain", false, READS_UV0)]);
    let registry = registry();
    for bad in [
        "builtin:mesh/cube".to_owned(),
        format!("asset:{}#material/reads_uv0", report.id),
        format!("asset:{}#mesh/Nope/0", report.id),
        "asset:018bcfe5-6800-7fff-bfff-ffffffffffff".to_owned(),
    ] {
        let asset: AssetRef = bad.parse().unwrap();
        let err = p.db.uv_stats(&asset, &registry).unwrap_err();
        assert!(matches!(err, AssetError::NotFound(_)), "{bad}: {err:?}");
    }
}

#[test]
fn uv_stats_names_which_set_was_generated() {
    use concordia_assets::{Sidecar, UvGeneration};
    let mut p = Project::new();
    let report = import(&mut p, &[quad("Plain", false, READS_UV0), no_uvs()]);
    let before = stats(&mut p, &report);
    assert!(
        before
            .iter()
            .all(|s| s.uv0.generated.is_none() && s.uv1.is_none()),
        "default settings generate nothing: {before:?}"
    );
    let json = serde_json::to_value(&before).unwrap();
    assert!(
        json[0]["uv0"].get("generated").is_none(),
        "absent, not null, when the set came from the source: {json}"
    );

    let path = Sidecar::path_for(&p.dir.path().join("uvs.gltf"));
    let mut sidecar = Sidecar::read(&path).unwrap();
    sidecar.settings["uvs"] = json!("generate_if_missing");
    sidecar.settings["uv1"] = json!("generate");
    sidecar.write(&path).unwrap();
    let report = p.db.import(Path::new("uvs.gltf")).unwrap();
    let stats = stats(&mut p, &report);

    let plain = part(&stats, "mesh/Plain/0");
    assert_eq!(plain.uv0.generated, None, "the quad had uv0");
    let uv1 = plain.uv1.as_ref().expect("uv1 was generated");
    assert_eq!(uv1.generated, Some(UvGeneration::Filled));

    let bare = stats
        .iter()
        .find(|s| s.sub_asset != "mesh/Plain/0")
        .expect("the part without UVs");
    assert_eq!(bare.uv0.generated, Some(UvGeneration::Filled));
    assert_eq!(
        bare.uv1.as_ref().and_then(|s| s.generated),
        Some(UvGeneration::Filled)
    );
    assert!(
        bare.warnings
            .iter()
            .all(|w| w.code != UvWarning::UVS_ALL_ZERO),
        "{:?}",
        bare.warnings
    );
    let json = serde_json::to_value(bare).unwrap();
    assert_eq!(json["uv0"]["generated"], json!("Filled"));
    assert!(
        !json.to_string().contains("source_vertices"),
        "the full provenance stays out of the result: {json}"
    );

    // One sub-asset reports its own sets; the Rust API keeps the full provenance.
    let one: AssetRef = format!("asset:{}#mesh/Plain/0", report.id).parse().unwrap();
    assert_eq!(&p.db.uv_stats(&one, &registry()).unwrap()[0], plain);
    let full = p.db.uv_provenance(&one).unwrap().unwrap();
    assert_eq!(
        (full.uv0, full.uv1, full.source_vertices),
        (None, Some(UvGeneration::Filled), 4)
    );
}
