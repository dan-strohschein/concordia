//! M5 5.4a: the Godot sample imported through the registered `godot` format, against the
//! oracle Godot 4.7 captured (`tests/fixtures/godot/oracle/scene_bounds.json`).

use std::collections::BTreeMap;

use concordia_interchange::testing::assert_no_silent_drop;
use concordia_interchange::{IxComponent, IxDocument, IxNode, IxScene, LowerOptions, lower};
use concordia_tests::godot_oracle::SceneBounds;
use concordia_tests::godot_sample::{self, ORACLE};
use concordia_tests::repo_root;
use glam::{DAffine3, DMat3, DQuat, DVec3};

/// One millimetre: the plan's tolerance for imported bounds.
const MM: f64 = 1e-3;

/// AABBs not compared, with why: Godot's AABB of these isn't the mesh's.
const AABB_SKIPPED: [(&str, &str); 3] = [
    (
        "OmniLight3D",
        "a light's AABB is its range; lights have no bounds in the engine",
    ),
    (
        "DirectionalLight3D",
        "a light's AABB is its range; lights have no bounds in the engine",
    ),
    (
        "GPUParticles3D",
        "the headless capture records an empty AABB for particles; 5.6 checks their bounds in godot_world",
    ),
];

fn import_sample() -> IxDocument {
    let formats = concordia_app::import_formats();
    let godot = formats
        .iter()
        .find(|f| f.name() == "godot")
        .expect("the godot format is registered");
    godot.read(&godot_sample::root()).expect("the sample reads")
}

fn oracle() -> SceneBounds {
    let path = repo_root().join(ORACLE).join("scene_bounds.json");
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn local(n: &IxNode) -> DAffine3 {
    let t = &n.transform;
    DAffine3::from_scale_rotation_translation(
        DVec3::from(t.scale),
        DQuat::from_array(t.rotation),
        DVec3::from(t.translation),
    )
}

/// Every node's world transform, by node path.
fn world(scene: &IxScene) -> BTreeMap<String, DAffine3> {
    let mut out: BTreeMap<String, DAffine3> = BTreeMap::new();
    for n in &scene.nodes {
        let parent = n.parent.as_ref().map_or(DAffine3::IDENTITY, |p| {
            *out.get(p.as_str()).expect("parents come before children")
        });
        out.insert(n.id.as_str().to_owned(), parent * local(n));
    }
    out
}

/// Godot's capture: basis columns then origin.
fn captured(t: &[f64; 12]) -> DAffine3 {
    DAffine3::from_mat3_translation(
        DMat3::from_cols_array(&[t[0], t[1], t[2], t[3], t[4], t[5], t[6], t[7], t[8]]),
        DVec3::new(t[9], t[10], t[11]),
    )
}

/// The local bounds of a model's first mesh, from its glb's POSITION accessor.
fn mesh_bounds(model: &str) -> (DVec3, DVec3) {
    let bytes = std::fs::read(godot_sample::root().join(model)).unwrap();
    let len = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    let json: serde_json::Value = serde_json::from_slice(&bytes[20..20 + len]).unwrap();
    let accessor = json["meshes"][0]["primitives"][0]["attributes"]["POSITION"]
        .as_u64()
        .unwrap() as usize;
    let v = |k: &str| {
        let a = &json["accessors"][accessor][k];
        DVec3::new(
            a[0].as_f64().unwrap(),
            a[1].as_f64().unwrap(),
            a[2].as_f64().unwrap(),
        )
    };
    (v("min"), v("max"))
}

/// `[position, size]` of `bounds` moved by `xf`, as Godot computes a global AABB.
fn world_aabb(xf: DAffine3, (min, max): (DVec3, DVec3)) -> [f64; 6] {
    let (mut lo, mut hi) = (DVec3::splat(f64::MAX), DVec3::splat(f64::MIN));
    for i in 0..8 {
        let c = DVec3::new(
            if i & 1 == 0 { min.x } else { max.x },
            if i & 2 == 0 { min.y } else { max.y },
            if i & 4 == 0 { min.z } else { max.z },
        );
        let p = xf.transform_point3(c);
        (lo, hi) = (lo.min(p), hi.max(p));
    }
    let size = hi - lo;
    [lo.x, lo.y, lo.z, size.x, size.y, size.z]
}

fn mesh_model(n: &IxNode) -> Option<String> {
    n.components.iter().find_map(|c| match c {
        IxComponent::MeshRenderer { mesh, .. } | IxComponent::SkinnedMesh { mesh, .. } => Some(
            mesh.asset
                .as_str()
                .trim_start_matches("godot:res://")
                .to_owned(),
        ),
        _ => None,
    })
}

#[test]
fn imported_world_bounds_match_godot_oracle() {
    assert_world_bounds_match_oracle();
}

/// Every Node3D transform and mesh AABB of the imported sample within 1 mm of Godot's capture
/// (shared with the M5 gate, `m5_godot_import`).
pub(crate) fn assert_world_bounds_match_oracle() {
    let doc = import_sample();
    let mut problems = Vec::new();
    let mut compared = (0, 0);
    for (file, nodes) in &oracle().scenes {
        let id = format!("godot:{file}");
        let scene = doc
            .scenes
            .iter()
            .find(|s| s.id.as_str() == id)
            .unwrap_or_else(|| panic!("{file} is imported"));
        let world = world(scene);
        for (path, want) in nodes {
            let Some(got) = world.get(path) else {
                problems.push(format!("{file} {path}: not imported"));
                continue;
            };
            if let Some(t) = &want.transform {
                let want_xf = captured(t);
                let moved = (got.translation - want_xf.translation).abs().max_element() > MM;
                if moved || !got.matrix3.abs_diff_eq(want_xf.matrix3, MM) {
                    problems.push(format!(
                        "{file} {path}: transform {got:?}, Godot {want_xf:?}"
                    ));
                }
                compared.0 += 1;
            }
            let Some(aabb) = want.aabb else { continue };
            if AABB_SKIPPED.iter().any(|(class, _)| *class == want.class) {
                continue;
            }
            let node = scene.nodes.iter().find(|n| n.id.as_str() == path).unwrap();
            let Some(model) = mesh_model(node) else {
                problems.push(format!(
                    "{file} {path}: {} has bounds but no mesh",
                    want.class
                ));
                continue;
            };
            let got_aabb = world_aabb(*got, mesh_bounds(&model));
            if got_aabb.iter().zip(aabb).any(|(a, b)| (a - b).abs() > MM) {
                problems.push(format!("{file} {path}: aabb {got_aabb:?}, Godot {aabb:?}"));
            }
            compared.1 += 1;
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    assert_eq!(
        compared,
        (45, 9),
        "every Node3D transform and every mesh AABB is compared"
    );
}

#[test]
fn godot_import_report_has_no_silent_drops() {
    let doc = import_sample();
    let root = godot_sample::root();
    let plan = lower(
        &doc,
        &LowerOptions::new("imported/godot", &root, "godot").unwrap(),
    )
    .unwrap();
    assert_no_silent_drop(&doc, &plan);
    assert_eq!(doc.scenes.len(), 2);
}
