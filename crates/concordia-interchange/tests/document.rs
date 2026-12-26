//! Interchange v1 documents: the generated schema, RON and JSON round trips, and versioning
//! (M5 5.1, ADR-0120).

mod common;

use common::*;
use concordia_interchange::*;
use proptest::prelude::*;

const SCHEMA_PATH: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/schema/interchange-v1.schema.json"
);

#[test]
fn ix_schema_json_matches_snapshot() {
    let generated = serde_json::to_string_pretty(&interchange_schema()).unwrap() + "\n";
    if std::env::var_os("CONCORDIA_WRITE_SCHEMA").is_some() {
        std::fs::write(SCHEMA_PATH, &generated).unwrap();
    }
    let committed = std::fs::read_to_string(SCHEMA_PATH).unwrap_or_default();
    assert!(
        committed == generated,
        "schema/interchange-v1.schema.json differs from the reflected types; review the change, \
         then regenerate it with CONCORDIA_WRITE_SCHEMA=1 cargo nextest run -p concordia-interchange \
         -E 'test(ix_schema_json_matches_snapshot)'"
    );
    let schema = interchange_schema();
    assert_eq!(schema["title"], "IxDocument");
    for def in ["IxNode", "IxComponent", "IxPbr", "ReportEntry", "IxSource"] {
        assert!(schema["$defs"].get(def).is_some(), "{def} is in the schema");
    }
}

#[test]
fn ix_rejects_unknown_major_version() {
    let mut d = doc();
    d.schema_version = "2.0".into();
    let json = to_json(&d).unwrap();
    let err = from_json(&json).unwrap_err();
    let IxError::UnsupportedVersion { found, supported } = &err else {
        panic!("expected UnsupportedVersion, got {err}");
    };
    assert_eq!(found, "2.0");
    assert!(supported.contains("1."), "{supported}");
    assert!(err.to_string().contains("1.x"), "{err}");
    let ron = to_ron(&doc())
        .unwrap()
        .replace(&format!("{CURRENT_VERSION:?}"), "\"2.0\"");
    assert!(matches!(
        from_ron(&ron),
        Err(IxError::UnsupportedVersion { .. })
    ));
    assert!(matches!(
        from_json(&json.replace("\"2.0\"", "\"one\"")),
        Err(IxError::BadVersion(_))
    ));
}

#[test]
fn ix_accepts_newer_minor_with_unknown_fields_reported() {
    let mut d = doc();
    // One minor past the current one, so the test keeps meaning "newer" across bumps.
    let newer = CURRENT_VERSION
        .split_once('.')
        .unwrap()
        .1
        .parse::<u32>()
        .unwrap()
        + 1;
    d.schema_version = format!("1.{newer}");
    d.scenes.push(scene("level", vec![node("a", None)]));
    let mut value: serde_json::Value = serde_json::from_str(&to_json(&d).unwrap()).unwrap();
    value["scenes"][0]["nodes"][0]["lightmap_index"] = 3.into();
    value["future_section"] = serde_json::json!({"x": 1});
    let loaded = from_json(&value.to_string()).unwrap();
    assert_eq!(
        loaded.version,
        SchemaVersion {
            major: 1,
            minor: newer
        }
    );
    assert_eq!(loaded.document.scenes[0].nodes[0].id, id("a"));
    let fields: Vec<&str> = loaded
        .entries
        .iter()
        .map(|e| e.source_ref.property_path.as_str())
        .collect();
    assert_eq!(
        fields,
        ["/future_section", "/scenes/0/nodes/0/lightmap_index"]
    );
    assert!(loaded.entries.iter().all(|e| e.severity == Severity::Info));
    assert_eq!(
        loaded.document.report.entries, loaded.entries,
        "they reach the import report"
    );
    // The same document at the current minor is refused: unknown fields are errors there.
    value["schema_version"] = CURRENT_VERSION.into();
    value.as_object_mut().unwrap().remove("future_section");
    let err = from_json(&value.to_string()).unwrap_err();
    assert!(err.to_string().contains("lightmap_index"), "{err}");
}

fn arb_text() -> impl Strategy<Value = String> {
    "[a-zA-Z0-9_:/ .-]{1,12}"
}

fn arb_f64() -> impl Strategy<Value = f64> {
    -1.0e6f64..1.0e6
}

fn arb_f32() -> impl Strategy<Value = f32> {
    -100.0f32..100.0
}

fn arb_trs() -> impl Strategy<Value = IxTrs> {
    (
        proptest::array::uniform3(arb_f64()),
        proptest::array::uniform4(-1.0f64..1.0),
        proptest::array::uniform3(0.01f64..10.0),
    )
        .prop_map(|(translation, rotation, scale)| IxTrs {
            translation,
            rotation,
            scale,
        })
}

fn arb_component() -> impl Strategy<Value = IxComponent> {
    prop_oneof![
        (arb_text(), arb_text(), any::<bool>()).prop_map(|(a, s, cast_shadows)| {
            IxComponent::MeshRenderer {
                mesh: IxMeshRef {
                    asset: IxId::new(a),
                    sub_path: s,
                },
                materials: vec![IxId::new("m")],
                cast_shadows,
            }
        }),
        (arb_f64(), arb_text()).prop_map(|(v, pipeline)| IxComponent::Light(IxLight {
            kind: IxLightKind::Spot {
                range: 3.0,
                inner_angle: 0.2,
                outer_angle: 0.4,
            },
            color: [1.0, 0.5, 0.25],
            intensity: IxLightIntensity {
                value: v,
                unit: IxLightUnit::Unitless {
                    source_pipeline: pipeline,
                },
            },
            shadows: true,
            angular_radius: 0.0,
            shadow: None,
            falloff_exponent: None,
            angle_attenuation: None,
            indirect_scale: 1.0,
            specular_scale: 1.0,
            volumetric_scale: 1.0,
        })),
        (arb_f64(), arb_f64()).prop_map(|(r, h)| IxComponent::Collider(IxCollider {
            shape: IxShape::Capsule {
                radius: r,
                half_height: h,
                axis: IxShapeAxis::Z,
            },
            offset: [r, h, 0.0],
            is_sensor: false,
            material: None,
            rotation: concordia_interchange::IDENTITY_ROTATION,
        })),
        (arb_text(), any::<i32>()).prop_map(|(t, n)| IxComponent::Unknown {
            source_type: t,
            raw: serde_json::json!({"n": n, "list": [1, 2]}),
        }),
    ]
}

fn arb_node() -> impl Strategy<Value = IxNode> {
    (
        arb_text(),
        arb_text(),
        proptest::option::of(arb_text()),
        arb_trs(),
        (any::<bool>(), any::<bool>()),
        proptest::collection::vec(arb_text(), 0..3),
        proptest::option::of(0u32..32),
        proptest::collection::vec(arb_component(), 0..3),
        proptest::collection::vec(arb_text(), 0..2),
    )
        .prop_map(
            |(
                id,
                name,
                parent,
                transform,
                (active, visible),
                tags,
                layer,
                components,
                instance_of,
            )| IxNode {
                id: IxId::new(id),
                name,
                parent: parent.map(IxId::new),
                transform,
                active,
                visible,
                tags,
                layer,
                collision: None,
                pickable: true,
                components,
                prefab_instance: None,
                instance_of,
            },
        )
}

fn arb_material() -> impl Strategy<Value = IxMaterial> {
    (arb_text(), arb_f32(), any::<bool>()).prop_map(|(name, x, fallback)| {
        let pbr = IxPbr {
            base_color: [x, 0.5, 0.25, 1.0],
            normal_texture: Some(texture_ref("t")),
            alpha_mode: IxAlphaMode::Mask { cutoff: 0.5 },
            ..IxPbr::default()
        };
        IxMaterial {
            id: IxId::new(name.clone()),
            name,
            model: (!fallback).then(|| pbr.clone()),
            fallback: fallback.then(|| IxFallback {
                reason: "custom shader".into(),
                nearest: pbr,
                instance_parameters: Vec::new(),
            }),
            source_shader: "ShaderMaterial".into(),
            parent: None,
            from_model: None,
            slang: None,
            instance_parameters: Vec::new(),
        }
    })
}

fn arb_document() -> impl Strategy<Value = IxDocument> {
    (
        proptest::collection::vec(arb_node(), 0..4),
        proptest::collection::vec(arb_material(), 0..3),
        prop_oneof![
            Just(IxCoordSys::ENGINE),
            Just(IxCoordSys::UNITY),
            Just(IxCoordSys::UNREAL)
        ],
        arb_text(),
    )
        .prop_map(|(nodes, materials, coords, version)| {
            let mut d = doc();
            d.source = IxSource::Godot {
                engine_version: version,
            };
            d.coordinate_system = coords;
            d.materials = materials;
            d.scenes.push(IxScene {
                id: IxId::new("s"),
                name: "s".into(),
                nodes,
            });
            d.report.push(ReportEntry::new(
                Severity::Dropped,
                ReportCategory::Component,
                SourceRef::default(),
                "f",
                "m",
            ));
            d
        })
}

proptest! {
    #[test]
    fn ix_document_roundtrips_ron_and_json(d in arb_document()) {
        let ron = to_ron(&d).unwrap();
        let from_ron = from_ron(&ron).unwrap().document;
        prop_assert_eq!(&from_ron, &d);
        let json = to_json(&from_ron).unwrap();
        let from_json = from_json(&json).unwrap().document;
        prop_assert_eq!(&from_json, &d);
        prop_assert_eq!(to_ron(&from_json).unwrap(), ron, "RON is canonical");
    }
}

#[test]
fn ix_rejects_unusable_node_ids() {
    for bad in ["", "a\u{7}b", "line\nbreak"] {
        let mut d = doc();
        d.scenes.push(scene("level", vec![node(bad, None)]));
        let err = from_json(&to_json(&d).unwrap()).unwrap_err();
        assert!(matches!(err, IxError::Invalid { .. }), "{bad:?}: {err}");
        assert!(err.to_string().contains("source id"), "{bad:?}: {err}");
    }
    assert!(
        id("a\u{7}b").problem().is_some(),
        "control characters are refused"
    );
    assert!(id("godot:level:/root/Fire").problem().is_none());
}

#[test]
fn interchange_version_is_1_46() {
    // 1.9 (M21 21.4) added IxDocument.meshes; 1.10 (M21 21.12) additive and premultiplied alpha
    // modes and IxPbr's cull, depth_test and depth_write; 1.11 (M21 21.6) IxNode.visible;
    // 1.12 (M21 21.5) skeleton rests, skins and animator playback; 1.13 and 1.15 unused (held
    // for 21.20); 1.14 (M21 21.10) per-instance parameters; 1.16 (M21 21.14b) translated
    // shaders; 1.17 (M21 21.20) property tracks on sampled clips; 1.18 (M21 21.12b) the
    // Modulate alpha mode; 1.19 (M21 cleanup) model meshes named by their surfaces; 1.20 material-parameter tracks and materials'
    // own per-instance parameters; 1.21 (M21 21.21) ring emission, particle shadows, facing,
    // angle and turbulence, styled text runs, blended borders and nine-part pictures; 1.22
    // unused; 1.23 (M21 21.19) billboards and 3D text;
    // 1.24 (M21 21.18) decals; 1.25 unused (held for 21.16, which needed no bump); 1.26 (M21
    // 21.17) sky materials and fog volumes; 1.27 (M21 21.22) particles' radial speed, its pivot
    // and curve, speed limits, and particle systems; 1.28 (M21 21.11) instanced meshes' colours, custom data, shadows and visible count; 1.29 (M21 21.25)
    // timers, signal links, picture bars and buttons, scroll boxes and tabs; 1.30 held for
    // 21.26; 1.31 (M21 21.27) pause modes; 1.32 (M21 21.36) text assets; 1.33 (M21 21.38) overlap events, (M21
    // 21.39) bone attachments, material overlays and animator clip libraries; 1.34 (M21 21.42,
    // 21.43, 21.44) resource references in scripts' exported values, text effects, ambient light,
    // height fog, background colours and sun shadows; 1.35 (M21 21.46) serde field defaults in
    // the schema (`default` on fields that may be left out); 1.36 (M21 21.47) particle warmup,
    // pivots, sort order, custom facing, mesh poses, velocity scaling, orbits, material
    // parameters, sphere coverage, plane size reach and effects saved as resources;
    // 1.37 (M21 21.48) material fog and shadow receiving, the Disabled pause mode, bus effects;
    // 1.38 (M21 21.49) UI elements' render transform and colour multiplies; 1.39 (M21 21.50)
    // node metadata; 1.40 (M21 21.51) emitter time scale and particle spawning; 1.41 (M21 21.53)
    // particle colliders' kill on contact and scene-depth collision; 1.42 and 1.43 held for
    // 21.54 and 21.55; 1.44 (M21 21.56) particle spawning at another emitter's deaths and
    // collisions, and particles following their emitter.
    // 1.45 (M21 21.58) dropdowns with item icons and spin boxes with a prefix and suffix.
    // 1.46 (M21 21.59) Ui-domain Slang materials, widget materials and baked noise textures.
    // 1.47 (M21 21.61) a material's parent (the shader or material it instances); 1.48 (M21
    // 21.63) the `Excluded` unit status; 1.49 (M21 21.68) the `{"map": {...}}` dictionary value.
    // 1.50 (M21 21.70) colour baked textures (`IxBakedTexture.rgba`); 1.51 (M21 21.73) a PBR
    // material's dielectric specular (`IxPbr.specular`); 1.52 (M21 21.75) a ring emission's arc;
    // 1.54 (M21 21.78) light strengths and falloff, body locks and inertia, a collider's
    // rotation and a PBR sheen; 1.55 (M21 21.80) tab padding and text line
    // spacing; 1.56 (M21 21.81) texture filters, a sheen's
    // mask and a Slang material's own World Position Offset bound; 1.58 (M21 21.85) a PBR
    // material's ambient flag, diffuse model and rim; 1.59 (M21 21.86) a post-process shader
    // after tone mapping and negative fog volume densities; 1.60 (M21 21.88) bones kept at their
    // source keys; 1.61 (M21 21.89) a surface's `generate_lods`; 1.62 (M21 21.95) a node's
    // `collision` bits and `pickable`; 1.63 (M21 21.94) emission randomness, shape scale, the
    // torus and steering turbulence; 1.64 (M21 21.93) a UI box's blend, an anchored box's
    // minimum size and a picture's expand mode; 1.65 (M21 21.96) the UI's blend space; 1.66
    // (M21 21.98) a skeleton's saved pose; 1.68 (M21 21.100) a navmesh volume's baked polygons
    // and a mesh's own culling bounds; 1.69 (M21 21.99) height fog's ground layer, sky blend and
    // volume reach, bloom blends, level weights, cap and whole-image share, the display
    // adjustment, screen-space AO and the eased spot cone; 1.70 (M21 21.101) a unitless energy
    // lights a surface 1 m from a local light as a unit sun does (lowering only); 1.71
    // (M21 21.102) a model's clip sample rate; 1.72 (M21 21.103) a rim not scaled by N·L, its
    // strength to 64; 1.73 (M21 21.107) the filmic tonemapper; 1.74 (M21 21.110) Burley diffuse;
    // 1.75 (M21 21.111) sun bias scales and the volumetric fog's ambient scale; 1.76 (M21
    // 21.119) a rim's power may be 0 (flat); 1.77 (M21 21.122) the Godot importer's grey default
    // material and its dropped surfaces without bounds (importer output only); 1.78 (M21 21.123) a
    // decal's filtered edges; 1.79 (M21 21.128) the Godot importer's grey default material as
    // measured (importer output only).
    assert_eq!(CURRENT_VERSION, "1.79");
    assert_eq!(version::CURRENT_MINOR, 79);
    assert_eq!(doc().schema_version, "1.79");
}
