//! The bundle, actors, ids, transforms, world bounds against the oracle, `/Engine` references
//! and the no-silent-drop rule.

use std::collections::BTreeMap;

use concordia_interchange::testing::assert_no_silent_drop;
use concordia_interchange::{
    IxComponent, IxDocument, IxFormat, IxNode, IxShape, IxTerrain, Severity, normalize,
};
use glam::{DAffine3, DMat3, DQuat, DVec3};
use serde_json::Value;

use crate::common::*;

/// One millimetre in engine units (metres).
const MM: f64 = 1e-3;

/// A manifest edit.
type Edit = fn(&mut Value);

#[test]
fn bundle_rejects_schema_invalid_manifest() {
    let cases: [(&str, Edit); 3] = [
        ("format", |m| m["format"] = Value::from("zip")),
        ("files", |m| {
            m.as_object_mut().unwrap().remove("files");
        }),
        ("glb_from_unreal", |m| m["glb_from_unreal"] = Value::from(7)),
    ];
    for (what, edit) in cases {
        let dir = edited(|root| edit_json(root, "bundle.json", edit));
        let err = format().read(dir.path()).expect_err(what).to_string();
        assert!(
            err.contains("bundle.json") && err.contains("schema"),
            "{what}: {err}"
        );
    }
    // A file that doesn't match its listed hash is refused too.
    let dir = edited(|_| {});
    std::fs::write(dir.path().join("sounds/Audio/S_Chime.wav"), b"RIFF").unwrap();
    let err = format().read(dir.path()).expect_err("hash").to_string();
    assert!(err.contains("S_Chime.wav"), "{err}");
    // So is a sidecar that breaks the schema.
    let dir = edited(|root| {
        edit_json(root, "materials/Materials/MI_Crate.json", |m| {
            m["kind"] = Value::from("texture")
        })
    });
    let err = format().read(dir.path()).expect_err("sidecar").to_string();
    assert!(err.contains("MI_Crate.json"), "{err}");
}

#[test]
fn bundle_level_actors_imported_with_stable_ids() {
    let doc = sample();
    assert_eq!(doc, sample(), "two reads are identical");
    assert_eq!(doc.scenes.len(), 1);
    let scene = &doc.scenes[0];
    assert_eq!(scene.id.as_str(), LEVEL);
    assert_eq!(scene.name, "Courtyard");
    let level: Value =
        serde_json::from_str(&std::fs::read_to_string(sample_root().join(LEVEL_FILE)).unwrap())
            .unwrap();
    for actor in level["scenes"][0]["nodes"].as_array().unwrap() {
        let id = actor["id"].as_str().unwrap();
        let n = scene
            .nodes
            .iter()
            .find(|n| n.id.as_str() == id)
            .unwrap_or_else(|| panic!("{id} is imported"));
        assert_eq!(n.name, actor["name"].as_str().unwrap());
        assert_eq!(
            n.parent.as_ref().map(|p| p.as_str()),
            actor["parent"].as_str()
        );
    }
    // Components below the root are child nodes `<actor>/<component>`, parented by attachment.
    let trigger = node(&doc, "BP_Door_C_1/Trigger");
    assert_eq!(
        trigger.parent.as_ref().unwrap().as_str(),
        format!("{ACTOR}BP_Door_C_1")
    );
    assert_eq!(trigger.transform.translation, [0.0, 100.0, 100.0]);
    let camera = node(&doc, "CineCameraActor_1/CameraComponent");
    assert_eq!(
        camera.parent.as_ref().unwrap().as_str(),
        format!("{ACTOR}CineCameraActor_1")
    );
    // Door tags and the Blueprint become a tag list and a translation unit.
    let door = node(&doc, "BP_Door_C_1");
    assert_eq!(door.tags, ["door"]);
    let script = find(door, |c| match c {
        IxComponent::Script(s) => Some(s),
        _ => None,
    });
    assert_eq!(script.source_path, "blueprints/BP_Door.json");
    assert!(doc.scripts.iter().any(|s| s.unit_id == script.unit_id));
    // Ids never depend on order: every node id is unique.
    let mut ids: Vec<&str> = scene.nodes.iter().map(|n| n.id.as_str()).collect();
    let count = ids.len();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), count, "node ids are unique");
}

fn quat_close(a: [f64; 4], b: [f64; 4]) -> bool {
    let dot: f64 = a.iter().zip(b).map(|(x, y)| x * y).sum();
    dot.abs() > 1.0 - 1e-9
}

#[test]
fn ue_transforms_normalized_cm_zup_to_engine() {
    let doc = normalize(sample()).unwrap();
    let crate1 = node(&doc, "Crate_1");
    let t = crate1.transform.translation;
    let want = [-2.0, 0.5, -3.0];
    assert!(
        t.iter().zip(want).all(|(a, b)| close(*a, b, 1e-9)),
        "Unreal (300, -200, 50) cm is engine {want:?} m, got {t:?}"
    );
    // Yaw 30° (turning +X towards +Y in Unreal) turns -Z towards +X in the engine.
    let crate2 = node(&doc, "Crate_2");
    let s = (15f64).to_radians().sin();
    let c = (15f64).to_radians().cos();
    assert!(
        quat_close(crate2.transform.rotation, [0.0, -s, 0.0, c]),
        "{:?}",
        crate2.transform.rotation
    );
    // Scale is permuted with the axes, never negated.
    let crate3 = node(&doc, "Crate_3");
    assert_eq!(crate3.transform.scale, [0.5; 3]);
    assert!(close(crate3.transform.translation[1], 0.75, 1e-9));
    // A camera looks where it looked: Unreal's forward through the rotation, then the basis.
    let raw = sample();
    let ue = node(&raw, "CineCameraActor_1").transform.rotation;
    let ue_forward = DQuat::from_array(ue) * DVec3::X;
    let want = DVec3::new(ue_forward.y, ue_forward.z, -ue_forward.x);
    let engine = DQuat::from_array(node(&doc, "CineCameraActor_1").transform.rotation);
    let got = engine * DVec3::NEG_Z;
    assert!((got - want).length() < 1e-6, "{got} vs {want}");
}

/// Every node's world transform in engine space, by id.
fn world(doc: &IxDocument) -> BTreeMap<String, DAffine3> {
    let mut out = BTreeMap::new();
    let nodes = &doc.scenes[0].nodes;
    let mut pending: Vec<&IxNode> = nodes.iter().collect();
    while !pending.is_empty() {
        let before = pending.len();
        pending.retain(|n| {
            let parent = match &n.parent {
                None => DAffine3::IDENTITY,
                Some(p) => match out.get(p.as_str()) {
                    Some(x) => *x,
                    None => return true,
                },
            };
            let t = &n.transform;
            let local = DAffine3::from_scale_rotation_translation(
                DVec3::from(t.scale),
                DQuat::from_array(t.rotation),
                DVec3::from(t.translation),
            );
            out.insert(n.id.as_str().to_owned(), parent * local);
            false
        });
        assert!(pending.len() < before, "parents resolve");
    }
    out
}

fn glb_bounds(path: &std::path::Path) -> (DVec3, DVec3) {
    let bytes = std::fs::read(path).unwrap();
    let len = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    let json: Value = serde_json::from_slice(&bytes[20..20 + len]).unwrap();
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

fn grow(b: &mut Option<(DVec3, DVec3)>, xf: DAffine3, (min, max): (DVec3, DVec3)) {
    for i in 0..8 {
        let c = DVec3::new(
            if i & 1 == 0 { min.x } else { max.x },
            if i & 2 == 0 { min.y } else { max.y },
            if i & 4 == 0 { min.z } else { max.z },
        );
        let p = xf.transform_point3(c);
        *b = Some(match *b {
            None => (p, p),
            Some((lo, hi)) => (lo.min(p), hi.max(p)),
        });
    }
}

/// A terrain's local box from its raw heightmap.
fn terrain_bounds(t: &IxTerrain) -> (DVec3, DVec3) {
    let asset = sample_asset_path(t.heightmap.as_str());
    let bytes = std::fs::read(sample_root().join(asset)).unwrap();
    let values: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_le_bytes(*c))
        .collect();
    let lo = f64::from(*values.iter().min().unwrap());
    let hi = f64::from(*values.iter().max().unwrap());
    let h = |v: f64| t.height_base + (t.height_scale - t.height_base) * v / 65535.0;
    let [a, b] = t.axes.unwrap().map(|a| DVec3::from(a.vector()));
    let corners = [
        DVec3::Y * h(lo),
        DVec3::Y * h(hi) + a * t.size[0] + b * t.size[1],
    ];
    (corners[0].min(corners[1]), corners[0].max(corners[1]))
}

fn sample_asset_path(id: &str) -> String {
    let doc = sample();
    doc.assets
        .iter()
        .find(|a| a.id.as_str() == id)
        .unwrap_or_else(|| panic!("asset {id}"))
        .path
        .clone()
}

/// The engine-space bounds of an actor's own nodes (its components, not attached actors).
fn actor_bounds(
    doc: &IxDocument,
    world: &BTreeMap<String, DAffine3>,
    id: &str,
) -> Option<(DVec3, DVec3)> {
    let mut b = None;
    let own = |n: &&IxNode| {
        let s = n.id.as_str();
        s == id
            || s.strip_prefix(id)
                .is_some_and(|r| r.starts_with('/') || r.starts_with('#'))
    };
    for n in doc.scenes[0].nodes.iter().filter(own) {
        let xf = world[n.id.as_str()];
        for c in &n.components {
            match c {
                IxComponent::MeshRenderer { mesh, .. } => {
                    let local = match mesh.asset.as_str() {
                        "builtin:mesh/cube" => (DVec3::splat(-0.5), DVec3::splat(0.5)),
                        asset => glb_bounds(&sample_root().join(sample_asset_path(asset))),
                    };
                    grow(&mut b, xf, local);
                }
                IxComponent::InstancedMesh {
                    mesh, instances, ..
                } => {
                    let local =
                        glb_bounds(&sample_root().join(sample_asset_path(mesh.asset.as_str())));
                    for t in instances {
                        let i = DAffine3::from_scale_rotation_translation(
                            DVec3::from(t.scale),
                            DQuat::from_array(t.rotation),
                            DVec3::from(t.translation),
                        );
                        grow(&mut b, xf * i, local);
                    }
                }
                IxComponent::Collider(col) if col.is_sensor => {
                    if let IxShape::Box { half_extents } = col.shape {
                        let (_, r, t) = xf.to_scale_rotation_translation();
                        let rigid = DAffine3::from_rotation_translation(r, t);
                        let h = DVec3::from(half_extents);
                        let o = DVec3::from(col.offset);
                        grow(&mut b, rigid, (o - h, o + h));
                    }
                }
                IxComponent::Terrain(t) => grow(&mut b, xf, terrain_bounds(t)),
                _ => {}
            }
        }
    }
    b
}

#[test]
fn imported_actor_world_bounds_match_unreal_oracle() {
    let doc = normalize(sample()).unwrap();
    let world = world(&doc);
    let oracle: Value = serde_json::from_str(
        &std::fs::read_to_string(sample_root().join("oracle/bounds.json")).unwrap(),
    )
    .unwrap();
    let mut problems = Vec::new();
    let mut compared = 0;
    for actor in oracle["levels"][0]["actors"].as_array().unwrap() {
        let id = actor["id"].as_str().unwrap();
        let v = |k: &str| -> DVec3 {
            let a = &actor[k];
            DVec3::new(
                a[0].as_f64().unwrap(),
                a[1].as_f64().unwrap(),
                a[2].as_f64().unwrap(),
            )
        };
        // Unreal space (cm) to engine space (m): (x, y, z) → (y, z, -x) / 100.
        let to_engine = DMat3::from_cols(DVec3::new(0.0, 0.0, -1.0), DVec3::X, DVec3::Y) * 0.01;
        let origin = to_engine * v("origin");
        let extent = (to_engine * v("extent")).abs();
        let Some((lo, hi)) = actor_bounds(&doc, &world, id) else {
            problems.push(format!("{id}: no bounds"));
            continue;
        };
        let (got_origin, got_extent) = ((lo + hi) / 2.0, (hi - lo) / 2.0);
        if (got_origin - origin).abs().max_element() > MM
            || (got_extent - extent).abs().max_element() > MM
        {
            problems.push(format!(
                "{id}: origin {got_origin} extent {got_extent}; oracle {origin} {extent}"
            ));
        }
        compared += 1;
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    assert_eq!(compared, 13, "every actor with bounds is compared");
}

#[test]
fn engine_content_reference_maps_to_default_and_reports() {
    let doc = sample();
    let marker = node(&doc, "Marker_1");
    let (mesh, materials) = find(marker, |c| match c {
        IxComponent::MeshRenderer {
            mesh, materials, ..
        } => Some((mesh, materials)),
        _ => None,
    });
    assert_eq!(mesh.asset.as_str(), "builtin:mesh/cube");
    assert!(
        materials.is_empty(),
        "the engine's default material is used"
    );
    let refs = entries(&doc, "engine_ref");
    for path in [
        "/Engine/BasicShapes/Cube.Cube",
        "/Engine/BasicShapes/BasicShapeMaterial.BasicShapeMaterial",
        "/Engine/EngineResources/DefaultTexture.DefaultTexture",
        "/Engine/EngineMaterials/DefaultNormal.DefaultNormal",
    ] {
        assert!(
            refs.iter().any(|e| e.message.contains(path)),
            "{path} is reported: {refs:#?}"
        );
    }
    assert!(refs.iter().all(|e| e.severity == Severity::Approximated));
    // The lowered scene draws the built-in cube.
    let plan = lowered(&doc, &sample_root());
    let scene = plan
        .files
        .iter()
        .find(|f| f.path.ends_with("Courtyard.scene.ron"))
        .unwrap();
    let concordia_interchange::lower::PlannedContent::Text(text) = &scene.content else {
        panic!("scenes are text")
    };
    assert!(text.contains("builtin:mesh/cube"), "{text}");
}

#[test]
fn unreal_import_report_has_no_silent_drops() {
    let doc = sample();
    let plan = lowered(&doc, &sample_root());
    assert_no_silent_drop(&doc, &plan);
    let unknown_actor =
        doc.scenes[0].nodes.iter().flat_map(|n| &n.components).any(
            |c| matches!(c, IxComponent::Unknown { source_type, .. } if source_type == "Actor"),
        );
    assert!(!unknown_actor, "actor records are read, not passed through");
    // Every Unreal component is a node or the actor node: none is lost before lowering.
    let level: Value =
        serde_json::from_str(&std::fs::read_to_string(sample_root().join(LEVEL_FILE)).unwrap())
            .unwrap();
    for actor in level["scenes"][0]["nodes"].as_array().unwrap() {
        let id = actor["id"].as_str().unwrap();
        for c in actor["components"].as_array().unwrap().iter().skip(1) {
            let raw = &c["Unknown"]["raw"];
            if raw["attach_parent"].is_null() {
                continue;
            }
            let child = format!("{id}/{}", raw["name"].as_str().unwrap());
            assert!(
                doc.scenes[0].nodes.iter().any(|n| n.id.as_str() == child),
                "{child} is a node"
            );
        }
    }
}

/// The error text of reading a broken copy of the sample.
fn refused(edit: impl FnOnce(&std::path::Path)) -> String {
    let dir = edited(|_| {});
    edit(dir.path());
    format().read(dir.path()).expect_err("refused").to_string()
}

#[test]
fn bundle_refuses_inconsistent_files_and_levels() {
    // Same size, different bytes: only the hash can tell.
    let err = refused(|root| {
        let path = root.join("sounds/Audio/S_Chime.wav");
        let mut bytes = std::fs::read(&path).unwrap();
        let last = bytes.len() - 1;
        bytes[last] ^= 0xff;
        std::fs::write(path, bytes).unwrap();
    });
    assert!(
        err.contains("S_Chime.wav") && err.contains("SHA-256"),
        "{err}"
    );
    // A level the manifest names but doesn't list among its files.
    let err = refused(|root| {
        edit_json(root, "bundle.json", |m| {
            m["files"]
                .as_array_mut()
                .unwrap()
                .retain(|f| f["path"] != LEVEL_FILE);
        })
    });
    assert!(err.contains("is not among the listed files"), "{err}");
    // A level in another coordinate system than the bundle's.
    let dir = edited(|root| {
        edit_json(root, LEVEL_FILE, |l| {
            l["coordinate_system"]["meters_per_unit"] = Value::from(1.0)
        })
    });
    let err = format()
        .read(dir.path())
        .expect_err("coordinates")
        .to_string();
    assert!(err.contains("coordinate system differs"), "{err}");
}

#[test]
fn every_skipped_export_is_reported() {
    let skipped = ["/Game/FX/P_Sparks.P_Sparks", "/Game/UI/W_Hud.W_Hud"];
    let dir = edited(|root| {
        edit_json(root, "bundle.json", |m| {
            m["skipped"] = skipped
                .iter()
                .map(|p| serde_json::json!({"object_path": p, "reason": "Cascade systems aren't exported"}))
                .collect();
        })
    });
    let doc = read(dir.path());
    let reported = entries(&doc, "skipped");
    for path in skipped {
        assert!(
            reported.iter().any(|e| e.message.contains(path)),
            "{path}: {reported:#?}"
        );
    }
}

#[test]
fn only_unread_properties_are_kept_as_leftovers() {
    let doc = sample();
    let leftovers: Vec<&serde_json::Map<String, Value>> = doc.scenes[0]
        .nodes
        .iter()
        .flat_map(|n| &n.components)
        .filter_map(|c| match c {
            IxComponent::Unknown { source_type, raw } if source_type.ends_with(":properties") => {
                raw["properties"].as_object()
            }
            _ => None,
        })
        .collect();
    assert!(
        leftovers.iter().all(|p| !p.is_empty()),
        "a component whose properties were all read keeps no leftovers: {leftovers:#?}"
    );
}
