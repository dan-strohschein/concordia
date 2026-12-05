//! M8 8.10a: a cape at rest, drawn. The fixture mannequin wears a cape built through the Engine
//! API (`concordia_tests::caped`); in play it falls from blown back and settles over the body
//! proxies, solved in ADR-0183's deterministic mode (the GPU solver when there is one), and the
//! renderer deforms its render mesh on the GPU from the simulated positions. Image checks need a
//! GPU on the chosen backend (`CONCORDIA_BACKEND`, else the platform's).

use base64::Engine as _;
use concordia_api::ApiErrorKind;
use concordia_core::math::{Mat3, Quat, Vec3};
use concordia_testkit::device_required;
use concordia_testkit::golden::{RgbaImage, assert_golden_on};
use concordia_tests::caped::Caped;
use serde_json::{Value, json};

fn backend() -> concordia_rhi::Backend {
    concordia_rhi_select::choose_from_env(Default::default()).expect("a valid CONCORDIA_BACKEND")
}

/// An M1 material file at `path`, imported; returns its reference.
fn material(rig: &mut Caped, path: &str, color: [f32; 3]) -> String {
    let [r, g, b] = color;
    let file = rig.root().join(path);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(
        file,
        format!("(base_color: ({r}, {g}, {b}, 1.0), metallic: 0.0, roughness: 1.0)\n"),
    )
    .unwrap();
    let out = rig.ok(
        "asset.import",
        json!({"path": path, "actor": concordia_tests::caped::ACTOR}),
    );
    format!("asset:{}", out["id"].as_str().unwrap())
}

/// Ground, sun and a camera behind the mannequin's left shoulder; returns the camera.
fn stage(rig: &mut Caped) -> Value {
    let ground = material(rig, "materials/ground.material.ron", [0.3, 0.35, 0.3]);
    let at = |t: [f32; 3], s: [f32; 3]| json!({"translation": t, "rotation": [0.0, 0.0, 0.0, 1.0], "scale": s});
    rig.spawn(json!({
        "Transform": at([0.0, -0.05, 0.0], [8.0, 0.1, 8.0]),
        "MeshRenderer": {"mesh": "builtin:mesh/cube", "material": ground}
    }));
    let sun = Quat::from_rotation_arc(Vec3::NEG_Z, Vec3::new(0.5, -1.0, 0.7).normalize());
    rig.spawn(json!({
        "Transform": {"translation": [0.0, 5.0, 0.0], "rotation": sun.to_array(), "scale": [1.0, 1.0, 1.0]},
        "DirectionalLight": {"color": [1.0, 0.96, 0.9], "illuminance_lux": 100000.0, "shadows": null}
    }));
    let eye = Vec3::new(1.7, 1.5, -2.6);
    let back = (eye - Vec3::new(0.0, 1.0, 0.0)).normalize();
    let right = Vec3::Y.cross(back).normalize();
    let rotation = Quat::from_mat3(&Mat3::from_cols(right, back.cross(right), back));
    rig.spawn(json!({
        "Transform": {"translation": eye.to_array(), "rotation": rotation.to_array(), "scale": [1.0, 1.0, 1.0]},
        "Camera": concordia_tests::post_pin::post_off(json!({
            "clear": [0.25, 0.35, 0.5, 1.0], "exposure_ev100": 15.0, "msaa": "X4", "priority": 0,
            "projection": {"Perspective": {"far": 100.0, "fov_y": 0.8, "near": 0.1}},
            "tonemap": "AgX"
        }))
    }))
}

#[test]
fn cloth_golden_cape_at_rest() {
    let mut rig = Caped::new("[cloth]\n\n[render]\n");
    let camera = stage(&mut rig);
    rig.ok("sim.step", json!({"ticks": 240}));
    let status = rig.status().expect("the cape is solved");
    assert!(status.max_speed < 0.2, "at rest: {status:?}");
    let params = json!({"camera": camera, "width": 480, "height": 270, "world": "play"});
    let image = match rig.engine.call(rig.session, "capture.screenshot", params) {
        Ok(shot) => {
            let png = base64::engine::general_purpose::STANDARD
                .decode(shot["image"]["data_base64"].as_str().unwrap())
                .unwrap();
            RgbaImage::from_png(&png).unwrap()
        }
        Err(e) if e.kind == ApiErrorKind::GpuUnavailable && !device_required(backend()) => return,
        Err(e) => panic!("capture.screenshot: {e:?}"),
    };
    let stats = rig.ok("render.stats", json!({}));
    let cloth = &stats["frame"]["cloth"];
    assert_eq!(cloth["garments"], 1, "{stats}");
    assert_eq!(
        cloth["deformed_vertices"].as_u64(),
        Some(rig.cape_mesh.positions.len() as u64),
        "the GPU wrote every render vertex: {cloth}"
    );
    assert_eq!(
        cloth["uploaded_bytes"].as_u64(),
        Some(rig.sim.positions.len() as u64 * 16),
        "only the simulation positions were uploaded: {cloth}"
    );
    assert_golden_on(Some(backend()), "cloth", "cape_at_rest", &image);
}
