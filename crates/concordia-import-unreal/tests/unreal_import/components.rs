//! Meshes, instanced meshes, lights, cameras and sounds.

use std::f64::consts::PI;

use concordia_interchange::{
    IxCamera, IxComponent, IxLight, IxLightKind, IxLightUnit, IxProjection, Severity,
};
use serde_json::{Value, json};

use crate::common::*;

fn light<'d>(doc: &'d concordia_interchange::IxDocument, id: &str) -> &'d IxLight {
    find(node(doc, id), |c| match c {
        IxComponent::Light(l) => Some(l),
        _ => None,
    })
}

fn srgb(c: f64) -> f64 {
    let c = c / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

#[test]
fn static_mesh_component_draws_its_glb_turned_into_unreal_axes() {
    let doc = sample();
    let mesh_node = node(&doc, "Crate_1#glb");
    assert_eq!(
        mesh_node.parent.as_ref().unwrap().as_str(),
        format!("{ACTOR}Crate_1")
    );
    // glb_from_unreal is (−Y, Z, X) and the basis change (Y, Z, −X): a half turn about up.
    let q = mesh_node.transform.rotation;
    assert!(close(q[2].abs(), 1.0, 1e-9), "{q:?}");
    let (mesh, materials) = find(mesh_node, |c| match c {
        IxComponent::MeshRenderer {
            mesh, materials, ..
        } => Some((mesh, materials)),
        _ => None,
    });
    assert_eq!(mesh.asset.as_str(), "unreal:/Game/Meshes/SM_Crate.SM_Crate");
    assert_eq!(mesh.sub_path, "mesh/mesh/0");
    assert_eq!(
        materials[0].as_str(),
        "unreal:/Game/Materials/MI_Crate.MI_Crate"
    );
}

#[test]
fn instanced_static_mesh_becomes_instanced_mesh_component() {
    for class in [
        "InstancedStaticMeshComponent",
        "HierarchicalInstancedStaticMeshComponent",
    ] {
        let dir = edited(|root| {
            edit_json(root, LEVEL_FILE, |level| {
                let crate1 = level_node(level, "Crate_1");
                let raw = &mut crate1["components"][1]["Unknown"];
                raw["source_type"] = Value::from(class);
                raw["raw"]["class"] = Value::from(format!("/Script/Engine.{class}"));
                let trs = |x: f64| json!({"translation": [x, 0.0, 0.0], "rotation": [0.0, 0.0, 0.0, 1.0], "scale": [1.0, 1.0, 1.0]});
                raw["raw"]["properties"]["instances"] = json!([trs(0.0), trs(100.0)]);
            })
        });
        let doc = read(dir.path());
        let mesh_node = node(&doc, "Crate_1#glb");
        let (mesh, instances) = find(mesh_node, |c| match c {
            IxComponent::InstancedMesh {
                mesh, instances, ..
            } => Some((mesh, instances)),
            _ => None,
        });
        assert_eq!(mesh.asset.as_str(), "unreal:/Game/Meshes/SM_Crate.SM_Crate");
        assert_eq!(instances.len(), 2, "{class}");
        // Instances are relative to the component; the glb node's half turn is undone.
        assert!(
            close(instances[1].translation[0], -100.0, 1e-9),
            "{instances:?}"
        );
        assert!(
            !mesh_node
                .components
                .iter()
                .any(|c| matches!(c, IxComponent::MeshRenderer { .. })),
            "{class}: instanced, not a single mesh"
        );
    }
    // Without instance transforms in the bundle the component is kept and reported.
    let dir = edited(|root| {
        edit_json(root, LEVEL_FILE, |level| {
            let raw = &mut level_node(level, "Crate_1")["components"][1]["Unknown"];
            raw["raw"]["class"] = Value::from("/Script/Engine.InstancedStaticMeshComponent");
        })
    });
    let doc = read(dir.path());
    let e = entries(&doc, "instances");
    assert!(
        e.iter().any(|e| e.severity == Severity::NeedsAgent),
        "{:#?}",
        doc.report.entries
    );
}

#[test]
fn sample_instanced_mesh_maps_with_its_exported_instances() {
    let doc = sample();
    let mesh_node = node(&doc, "CrateRow_1#glb");
    let (mesh, instances) = find(mesh_node, |c| match c {
        IxComponent::InstancedMesh {
            mesh, instances, ..
        } => Some((mesh, instances)),
        _ => None,
    });
    assert_eq!(mesh.asset.as_str(), "unreal:/Game/Meshes/SM_Crate.SM_Crate");
    assert_eq!(instances.len(), 4, "{instances:?}");
    // Relative to the component, through the glb node's half turn about up: (x, y, z) → (−x, −y, z).
    let want = [
        [0.0, 0.0, 0.0],
        [-120.0, 0.0, 0.0],
        [-240.0, 0.0, 0.0],
        [-60.0, 0.0, 100.0],
    ];
    for (got, want) in instances.iter().zip(want) {
        assert!(
            got.translation
                .iter()
                .zip(want)
                .all(|(a, b)| close(*a, b, 1e-6)),
            "{got:?} != {want:?}"
        );
    }
    assert!(
        entries(&doc, "instances").is_empty(),
        "the exporter wrote the instances: {:#?}",
        entries(&doc, "instances")
    );
}

#[test]
fn ue_light_units_converted() {
    let doc = sample();
    let sun = light(&doc, "DirectionalLight_1");
    assert_eq!(sun.kind, IxLightKind::Directional);
    assert_eq!(sun.intensity.value, 10.0);
    assert_eq!(sun.intensity.unit, IxLightUnit::Lux);
    let want = [255.0, 244.0, 214.0].map(srgb);
    assert!(
        sun.color
            .iter()
            .zip(want)
            .all(|(a, b)| close(f64::from(*a), b, 1e-6))
    );
    assert!(sun.shadows);

    let point = light(&doc, "PointLight_1");
    assert_eq!(point.kind, IxLightKind::Point { range: 1000.0 });
    assert_eq!(point.intensity.unit, IxLightUnit::Candela);
    assert_eq!(point.intensity.value, 8.0);

    // Unreal spot lumens spread over the cone's solid angle, 2π(1 − cos θ).
    let spot = light(&doc, "SpotLight_1");
    let IxLightKind::Spot {
        range,
        inner_angle,
        outer_angle,
    } = spot.kind
    else {
        panic!("{spot:?}")
    };
    assert_eq!(range, 1500.0);
    assert!(close(inner_angle, 20f64.to_radians(), 1e-9));
    assert!(close(outer_angle, 40f64.to_radians(), 1e-9));
    assert_eq!(spot.intensity.unit, IxLightUnit::Candela);
    let cd = 1200.0 / (2.0 * PI * (1.0 - 40f64.to_radians().cos()));
    assert!(close(spot.intensity.value, cd, 1e-9), "{spot:?}");

    // A rect light is a hemisphere spot, reported; unitless is 1/625 cd.
    let rect = light(&doc, "RectLight_1");
    assert!(matches!(rect.kind, IxLightKind::Spot { .. }), "{rect:?}");
    assert_eq!(rect.intensity.unit, IxLightUnit::Candela);
    assert!(close(rect.intensity.value, 15.0 / 625.0, 1e-12));
    assert!(
        entries(&doc, "rect_light")
            .iter()
            .any(|e| e.severity == Severity::Approximated)
    );

    // Other units on point lights: lumens over 4π, unitless over 625.
    for (units, value, want) in [
        ("LUMENS", 400.0, 400.0 / (4.0 * PI)),
        ("UNITLESS", 625.0, 1.0),
    ] {
        let dir = edited(|root| {
            edit_json(root, LEVEL_FILE, |level| {
                let p = &mut level_node(level, "PointLight_1")["components"][1]["Unknown"]["raw"]["properties"];
                p["intensity_units"] = Value::from(units);
                p["intensity"] = Value::from(value);
            })
        });
        let doc = read(dir.path());
        let point = light(&doc, "PointLight_1");
        assert_eq!(point.intensity.unit, IxLightUnit::Candela, "{units}");
        assert!(
            close(point.intensity.value, want, 1e-9),
            "{units}: {point:?}"
        );
    }

    // The sky light is not a light: it is the environment's (or reported until it maps).
    let sky = node(&doc, "SkyLight_1");
    assert!(
        !sky.components
            .iter()
            .any(|c| matches!(c, IxComponent::Light(_))),
        "{sky:?}"
    );
}

#[test]
fn cine_camera_filmback_to_fov() {
    let doc = sample();
    let cam: &IxCamera = find(
        node(&doc, "CineCameraActor_1/CameraComponent"),
        |c| match c {
            IxComponent::Camera(c) => Some(c),
            _ => None,
        },
    );
    let IxProjection::Perspective { fov_y, near, far } = cam.projection else {
        panic!("{cam:?}")
    };
    // Vertical field of view from the sensor height and the focal length.
    let want = 2.0 * (13.365f64 / (2.0 * 35.0)).atan();
    assert!(close(fov_y, want, 1e-9), "{fov_y} vs {want}");
    assert!(near > 0.0 && far > near);

    // A plain camera's field of view is horizontal; the vertical one follows the aspect.
    let dir = edited(|root| {
        edit_json(root, LEVEL_FILE, |level| {
            let raw = &mut level_node(level, "CineCameraActor_1")["components"][1]["Unknown"];
            raw["source_type"] = Value::from("CameraComponent");
            raw["raw"]["class"] = Value::from("/Script/Engine.CameraComponent");
            raw["raw"]["properties"]["field_of_view"] = Value::from(90.0);
        })
    });
    let doc = read(dir.path());
    let cam: &IxCamera = find(
        node(&doc, "CineCameraActor_1/CameraComponent"),
        |c| match c {
            IxComponent::Camera(c) => Some(c),
            _ => None,
        },
    );
    let IxProjection::Perspective { fov_y, .. } = cam.projection else {
        panic!("{cam:?}")
    };
    let want = 2.0 * ((45f64).to_radians().tan() / 1.777778).atan();
    assert!(close(fov_y, want, 1e-6), "{fov_y} vs {want}");
}

#[test]
fn sound_wave_becomes_audio_source() {
    let doc = sample();
    let (clip, volume) = find(node(&doc, "AmbientSound_1"), |c| match c {
        IxComponent::AudioSource { clip, volume, .. } => Some((clip, volume)),
        _ => None,
    });
    assert_eq!(
        clip.as_ref().unwrap().as_str(),
        "unreal:/Game/Audio/S_Chime.S_Chime"
    );
    assert!(close(f64::from(*volume), 0.8, 1e-6));
}

#[test]
fn sound_cue_reported_needs_agent() {
    let cue = "/Game/Audio/SC_Chime.SC_Chime";
    let dir = edited(|root| {
        edit_json(root, LEVEL_FILE, |level| {
            level_node(level, "AmbientSound_1")["components"][1]["Unknown"]["raw"]["properties"]
                ["sound"] = Value::from(cue);
        });
        edit_json(root, "bundle.json", |m| {
            m["skipped"] =
                json!([{"object_path": cue, "reason": "no exporter for class SoundCue"}]);
        });
    });
    let doc = read(dir.path());
    let e = entries(&doc, "sound_cue");
    assert!(
        e.iter()
            .any(|e| e.severity == Severity::NeedsAgent && e.message.contains(cue)),
        "{:#?}",
        doc.report.entries
    );
    let clip = find(node(&doc, "AmbientSound_1"), |c| match c {
        IxComponent::AudioSource { clip, .. } => Some(clip),
        _ => None,
    });
    assert!(clip.is_none(), "a cue has no clip until an agent picks one");
}

#[test]
fn sky_light_and_height_fog_become_environment() {
    let doc = sample();
    let env = |id: &str| -> concordia_interchange::IxEnvironment {
        find(node(&doc, id), |c| match c {
            IxComponent::Environment(e) => Some(e.clone()),
            _ => None,
        })
    };
    let sky = env("SkyLight_1").sky.expect("the sky light");
    assert_eq!((sky.energy, sky.color), (1.0, [1.0; 3]));
    assert!(sky.panorama.is_none(), "a captured scene has no panorama");
    let fog = env("ExponentialHeightFog_1").fog.expect("the fog");
    // Unreal's factors read per metre; the document is in centimetres.
    assert!(close(fog.density, 0.02 / 100.0, 1e-12), "{fog:?}");
    assert!(close(fog.height_falloff, 0.2 / 100.0, 1e-12), "{fog:?}");
    assert!(fog.albedo.iter().all(|a| (0.0..=1.0).contains(a)));
    for feature in ["sky_capture", "fog_scale"] {
        assert!(
            entries(&doc, feature)
                .iter()
                .any(|e| e.severity == Severity::Approximated),
            "{feature}: {:#?}",
            doc.report.entries
        );
    }
}

#[test]
fn audio_component_playback_settings_map() {
    let doc = sample();
    let (autoplay, pitch) = find(node(&doc, "AmbientSound_1"), |c| match c {
        IxComponent::AudioSource {
            autoplay, pitch, ..
        } => Some((*autoplay, *pitch)),
        _ => None,
    });
    assert!(autoplay, "auto_activate");
    assert_eq!(pitch, 1.0);
}

/// Every camera in the document.
fn cameras(doc: &concordia_interchange::IxDocument) -> Vec<&IxCamera> {
    doc.scenes[0]
        .nodes
        .iter()
        .flat_map(|n| &n.components)
        .filter_map(|c| match c {
            IxComponent::Camera(c) => Some(c),
            _ => None,
        })
        .collect()
}

#[test]
fn unreal_defaults_fill_missing_properties() {
    let dir = edited(|root| {
        edit_json(root, LEVEL_FILE, |level| {
            let props = |level: &mut Value, actor: &str| {
                level_node(level, actor)["components"][1]["Unknown"]["raw"]["properties"]
                    .as_object_mut()
                    .unwrap()
                    .clone()
            };
            for (actor, key) in [
                ("SkyLight_1", "intensity"),
                ("AmbientSound_1", "auto_activate"),
            ] {
                let mut p = props(level, actor);
                p.remove(key);
                level_node(level, actor)["components"][1]["Unknown"]["raw"]["properties"] =
                    Value::Object(p);
            }
        })
    });
    let doc = read(dir.path());
    // A sky light's intensity defaults to 1; an audio component auto-activates.
    let sky = find(node(&doc, "SkyLight_1"), |c| match c {
        IxComponent::Environment(e) => e.sky.clone(),
        _ => None,
    });
    assert_eq!(sky.energy, 1.0);
    let autoplay = find(node(&doc, "AmbientSound_1"), |c| match c {
        IxComponent::AudioSource { autoplay, .. } => Some(*autoplay),
        _ => None,
    });
    assert!(
        autoplay,
        "Unreal's audio components auto-activate by default"
    );
}

#[test]
fn fog_sits_at_the_actor_and_cameras_clip_at_ten_centimetres() {
    let doc = sample();
    let fog = find(node(&doc, "ExponentialHeightFog_1"), |c| match c {
        IxComponent::Environment(e) => e.fog.clone(),
        _ => None,
    });
    assert_eq!(fog.base_height, 200.0, "the actor's Z in centimetres");
    let cams = cameras(&doc);
    assert!(!cams.is_empty());
    for cam in cams {
        let near = match cam.projection {
            IxProjection::Perspective { near, .. } | IxProjection::Orthographic { near, .. } => {
                near
            }
        };
        assert_eq!(near, 10.0, "Unreal's default near clip plane is 10 cm");
    }
}

#[test]
fn rect_light_lumens_spread_over_pi_steradians() {
    let dir = edited(|root| {
        edit_json(root, LEVEL_FILE, |level| {
            let p = &mut level_node(level, "RectLight_1")["components"][1]["Unknown"]["raw"]["properties"];
            p["intensity_units"] = Value::from("LUMENS");
            p["intensity"] = Value::from(1000.0);
        })
    });
    let doc = read(dir.path());
    let l = light(&doc, "RectLight_1");
    assert_eq!(l.intensity.unit, IxLightUnit::Candela);
    assert!(close(l.intensity.value, 1000.0 / PI, 1e-9), "{l:?}");
}
