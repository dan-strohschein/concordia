//! `capture.screenshot` and `render.stats` through the Engine API (M1 phase 1.5; the closure
//! budget, M2 2.3b; hot reload of materials, meshes and textures, 2.3c). GPU cases skip without a GPU unless CONCORDIA_REQUIRE_GPU=1.

mod common;

use std::sync::Arc;

use base64::Engine as _;
use concordia_api::{Engine, EngineConfig, EngineModule, MethodInfo, params_schema};
use concordia_assets::{AssetsModule, read_material, write_material};
use concordia_core::id::SessionId;
use concordia_core::log::LogRing;
use concordia_material::{ClosureBudget, fit_budget};
use concordia_render::{CaptureScreenshot, DeviceFactory, RenderModule};
use concordia_rhi::RhiError;
use serde_json::{Value, json};

struct Harness {
    engine: Engine,
    session: SessionId,
    dir: tempfile::TempDir,
}

impl Harness {
    fn with(factory: DeviceFactory) -> Self {
        Self::configured(
            RenderModule::new(
                factory,
                Arc::new(concordia_testkit::shaders::shader_compiler()),
            ),
            None,
        )
    }

    /// An engine whose render module is `render`, logging into `ring` when given.
    fn configured(render: RenderModule, ring: Option<Arc<LogRing>>) -> Self {
        Self::configured_in(tempfile::tempdir().unwrap(), render, ring)
    }

    /// [`Harness::configured`] with the project at `dir`.
    fn configured_in(
        dir: tempfile::TempDir,
        render: RenderModule,
        ring: Option<Arc<LogRing>>,
    ) -> Self {
        let mut config = EngineConfig::new(dir.path());
        config.log_ring = ring;
        let modules: Vec<Arc<dyn EngineModule>> = vec![
            Arc::new(
                AssetsModule::new(dir.path())
                    .with_importer(Arc::new(concordia_import_gltf::GltfImporter)),
            ),
            Arc::new(render),
        ];
        config.modules = modules;
        let mut engine = Engine::new(config).unwrap();
        let session = engine.open_session();
        let scene = json!({"path": "scenes/test.scene.ron", "name": "Test", "actor": "agent:test"});
        engine.call(session, "scene.new", scene).expect("scene.new");
        Self {
            engine,
            session,
            dir,
        }
    }

    /// A harness on the real GPU, or None (skip) without one unless required.
    fn gpu() -> Option<Self> {
        has_gpu().then(|| Self::with(Arc::new(common::open_device)))
    }

    fn call(&mut self, method: &str, params: Value) -> Result<Value, concordia_api::ApiError> {
        self.engine.call(self.session, method, params)
    }

    fn ok(&mut self, method: &str, params: Value) -> Value {
        self.call(method, params)
            .unwrap_or_else(|e| panic!("{method}: {e:?}"))
    }

    /// A lit cube in front of a camera; returns the camera id.
    fn cube_scene(&mut self) -> Value {
        self.ok("entity.spawn", json!({"actor": "agent:test", "components": {
            "Transform": {"translation": [0.0, 0.0, 0.0], "rotation": [0.2, 0.3, 0.0, 0.93], "scale": [1.0, 1.0, 1.0]},
            "MeshRenderer": {"mesh": "builtin:mesh/cube", "material": "builtin:material/default"},
        }}));
        self.ok("entity.spawn", json!({"actor": "agent:test", "components": {
            "Transform": {"translation": [0.0, 0.0, 0.0], "rotation": [-0.38, 0.0, 0.0, 0.92], "scale": [1.0, 1.0, 1.0]},
            "DirectionalLight": {},
        }}));
        let camera = self.ok("entity.spawn", json!({"actor": "agent:test", "components": {
            "Transform": {"translation": [0.0, 0.0, 4.0], "rotation": [0.0, 0.0, 0.0, 1.0], "scale": [1.0, 1.0, 1.0]},
            "Camera": reference_camera(),
        }}));
        camera["id"].clone()
    }
}

/// A camera pinned post-off (`Camera::reference`, ADR-0345), as `entity.spawn` takes it.
fn reference_camera() -> Value {
    serde_json::to_value(concordia_render::Camera::reference()).unwrap()
}

/// Whether a GPU is present (failing when one is required but missing).
fn has_gpu() -> bool {
    common::has_device()
}

fn png_size(result: &Value) -> (u32, u32) {
    assert_eq!(result["image"]["mime_type"], "image/png");
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(result["image"]["data_base64"].as_str().unwrap())
        .unwrap();
    assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n", "PNG signature");
    let be = |i: usize| u32::from_be_bytes(bytes[i..i + 4].try_into().unwrap());
    (be(16), be(20))
}

#[test]
fn capture_screenshot_is_the_requested_size() {
    let Some(mut h) = Harness::gpu() else { return };
    h.cube_scene();
    let result = h.ok("capture.screenshot", json!({"width": 320, "height": 200}));
    assert_eq!(png_size(&result), (320, 200));
    assert_eq!(
        (result["width"].as_u64(), result["height"].as_u64()),
        (Some(320), Some(200))
    );
}

#[test]
fn capture_screenshot_defaults_to_an_agent_sized_768_by_432() {
    let Some(mut h) = Harness::gpu() else { return };
    h.cube_scene();
    assert_eq!(png_size(&h.ok("capture.screenshot", json!({}))), (768, 432));
}

#[test]
fn capture_twice_without_sim_change_is_byte_identical() {
    let Some(mut h) = Harness::gpu() else { return };
    h.cube_scene();
    let a = h.ok("capture.screenshot", json!({"width": 64, "height": 64}));
    let b = h.ok("capture.screenshot", json!({"width": 64, "height": 64}));
    assert_eq!(a["image"], b["image"]);
}

#[test]
fn capture_screenshot_reports_sim_tick_and_frame() {
    let Some(mut h) = Harness::gpu() else { return };
    h.cube_scene();
    let edit = h.ok("capture.screenshot", json!({"width": 16, "height": 16}));
    assert_eq!(edit["sim_tick"], 0);
    h.ok("sim.step", json!({"ticks": 5}));
    let play = h.ok(
        "capture.screenshot",
        json!({"width": 16, "height": 16, "world": "play"}),
    );
    assert_eq!(play["sim_tick"], 5);
    assert_eq!(
        play["frame"].as_u64(),
        edit["frame"].as_u64().map(|f| f + 1),
        "frames count captures"
    );
}

/// M16 16.8: a capture that primes auto-exposure (the default since the gate) reports the frame
/// `render.stats` records it under, so perf runs find its readback time (the priming frame is
/// counted but isn't the capture's label).
#[test]
fn a_priming_capture_reports_the_frame_render_stats_records() {
    if !has_gpu() {
        return;
    }
    let render = RenderModule::new(
        Arc::new(common::open_device),
        Arc::new(concordia_testkit::shaders::shader_compiler()),
    )
    .with_perf_mode(true);
    let mut h = Harness::configured(render, None);
    let camera = h.cube_scene();
    h.ok(
        "component.patch",
        json!({"actor": "agent:test", "entity": camera, "component": "Camera",
        "patch": {"exposure": {"mode": {"Auto": {}}}}}),
    );
    for _ in 0..2 {
        let shot = h.ok("capture.screenshot", json!({"width": 32, "height": 32}));
        let mut stats = Value::Null;
        for _ in 0..200 {
            stats = h.ok("render.stats", json!({}))["frame"].clone();
            if stats["frame"] == shot["frame"] {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(stats["frame"], shot["frame"], "{stats}");
    }
}

#[test]
fn capture_screenshot_with_unknown_camera_returns_invalid_params() {
    let Some(mut h) = Harness::gpu() else { return };
    h.cube_scene();
    let not_a_camera = h.ok(
        "entity.spawn",
        json!({"actor": "agent:test", "components": {}}),
    )["id"]
        .clone();
    let err = h
        .call("capture.screenshot", json!({"camera": not_a_camera}))
        .unwrap_err();
    assert_eq!(err.data.kind, "InvalidParams", "{err:?}");
    assert!(err.message.contains("Camera"), "{}", err.message);
}

#[test]
fn capture_without_a_gpu_is_gpu_unavailable() {
    let mut h = Harness::with(Arc::new(|| {
        Err(RhiError::NoDevice {
            reason: "test: no GPU".into(),
        })
    }));
    h.cube_scene();
    let err = h.call("capture.screenshot", json!({})).unwrap_err();
    assert_eq!((err.code(), err.data.kind), (-32013, "GpuUnavailable"));
    assert!(err.message.contains("test: no GPU"), "{}", err.message);
}

#[test]
fn render_module_registers_components_and_the_method() {
    let h = Harness::with(Arc::new(|| {
        Err(RhiError::NoDevice {
            reason: "unused".into(),
        })
    }));
    assert!(h.engine.methods().get("capture.screenshot").is_some());
    assert!(h.engine.registry().get_by_name("Camera").is_some());
    let _ = RenderModule::new(
        Arc::new(common::open_device),
        Arc::new(concordia_testkit::shaders::shader_compiler()),
    )
    .methods();
}

#[test]
fn capture_screenshot_schema_is_reflect_generated() {
    insta::assert_json_snapshot!(params_schema(&MethodInfo::of::<CaptureScreenshot>()));
}

#[test]
fn compiled_shaders_are_kept_in_the_project_ddc_for_the_next_start() {
    if !has_gpu() {
        return;
    }
    // The development compiler `concordia-app` injects (M19 19.2): `slangc` behind the DDC.
    let dir = tempfile::tempdir().unwrap();
    let compiler = concordia_shaders::dev_compiler(&dir.path().join(".concordia/ddc")).unwrap();
    let render = RenderModule::new(Arc::new(common::open_device), compiler);
    let mut h = Harness::configured_in(dir, render, None);
    h.cube_scene();
    h.ok("capture.screenshot", json!({"width": 32, "height": 32}));
    let ddc = h.dir.path().join(".concordia/ddc");
    let entries = walk(&ddc);
    assert!(
        entries >= 4,
        "shader modules cached in {}: {entries} files",
        ddc.display()
    );
}

fn walk(dir: &std::path::Path) -> usize {
    std::fs::read_dir(dir).map_or(0, |entries| {
        entries
            .flatten()
            .map(|e| {
                if e.path().is_dir() {
                    walk(&e.path())
                } else {
                    1
                }
            })
            .sum()
    })
}

#[test]
fn render_stats_reports_the_last_frame() {
    let Some(mut h) = Harness::gpu() else { return };
    assert_eq!(
        h.ok("render.stats", json!({}))["frame"],
        Value::Null,
        "nothing rendered yet"
    );
    h.cube_scene();
    h.ok(
        "capture.screenshot",
        json!({"width": 320, "height": 180, "view_mode": "wireframe"}),
    );
    // The GPU time arrives from the device's completion handler, just after the readback.
    let mut frame = Value::Null;
    for _ in 0..100 {
        frame = h.ok("render.stats", json!({}))["frame"].clone();
        if frame["gpu_ms"].is_number() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert_eq!(frame["width"], 320, "{frame}");
    assert_eq!(frame["height"], 180);
    assert_eq!(frame["view_mode"], "wireframe");
    assert_eq!(frame["draws"], 1);
    assert_eq!(frame["culled"], 0);
    assert_eq!(frame["draw_calls"], 1);
    assert_eq!(frame["triangles"], 12, "a cube");
    assert!(frame["cpu_ms"].as_f64().unwrap() > 0.0, "{frame}");
    assert!(frame["gpu_ms"].as_f64().unwrap() > 0.0, "{frame}");
    assert!(frame["memory_bytes"].as_u64().unwrap() > 0, "{frame}");
    assert_eq!(frame["pass_timing"], "off", "perf mode is off by default");
    assert_eq!(frame["passes"], json!([]));
}

/// With perf mode on (`concordia perf run`), `render.stats` names each pass with its GPU time.
/// The last frame's `render.stats` `post` block once its passes are timed (perf mode).
fn timed_post(h: &mut Harness) -> Value {
    h.ok("capture.screenshot", json!({"width": 320, "height": 180}));
    let mut frame = Value::Null;
    for _ in 0..100 {
        frame = h.ok("render.stats", json!({}))["frame"].clone();
        if frame["passes"].as_array().is_some_and(|p| !p.is_empty()) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    frame["post"].clone()
}

/// `render.stats` `post` (M16 16.7a): with everything off the block is there with no pass, the
/// tonemap's time and the 0.8 ms line; with bloom on it names `post.bloom` with its time, totals
/// it with the tonemap, and echoes the live settings.
#[test]
fn render_stats_reports_post_passes() {
    if !has_gpu() {
        return;
    }
    let render = RenderModule::new(
        Arc::new(common::open_device),
        Arc::new(concordia_testkit::shaders::shader_compiler()),
    )
    .with_perf_mode(true);
    let mut h = Harness::configured(render, None);
    let camera = h.cube_scene();
    let off = timed_post(&mut h);
    assert_eq!(off["passes"], json!([]), "{off}");
    assert_eq!(off["line_ms"], 0.8, "{off}");
    assert_eq!(off["bloom"]["on"], false, "{off}");
    let tonemap = off["tonemap_ms"].as_f64().expect("the tonemap is timed");
    assert_eq!(off["gpu_ms"].as_f64(), Some(tonemap), "{off}");

    h.ok(
        "component.patch",
        json!({"actor": "agent:test", "entity": camera, "component": "Camera",
        "patch": {"bloom": {"intensity": 0.3, "threshold": 1.5}}}),
    );
    let on = timed_post(&mut h);
    let passes = on["passes"].as_array().expect("passes");
    let names: Vec<&str> = passes.iter().map(|p| p["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["post.bloom"], "{on}");
    let bloom = passes[0]["gpu_ms"].as_f64().unwrap();
    assert!(bloom > 0.0, "{on}");
    let total = on["gpu_ms"].as_f64().unwrap();
    let tonemap = on["tonemap_ms"].as_f64().unwrap();
    assert!((total - (bloom + tonemap)).abs() < 1e-9, "{on}");
    assert_eq!(on["bloom"]["on"], true, "{on}");
    let settings = &on["bloom"]["settings"];
    assert_eq!(settings["intensity"].as_f64(), Some(0.3f32 as f64), "{on}");
    assert_eq!(settings["threshold"], 1.5, "{on}");
    assert_eq!(off["exposure"]["mode"], "manual", "{off}");
    assert!(off["exposure"]["adapted_ev100"].is_null(), "{off}");
    assert!(off["exposure"]["target_ev100"].is_null(), "{off}");
    assert_eq!(off["depth_of_field"]["on"], false, "{off}");

    // Auto-exposure (16.2), depth of field (16.4) and motion blur (16.5): their passes and live
    // settings.
    h.ok(
        "component.patch",
        json!({"actor": "agent:test", "entity": camera, "component": "Camera",
        "patch": {"exposure": {"mode": {"Auto": {}}},
            "depth_of_field": {"enabled": true, "aperture": 2.8, "focus_distance": 3.5},
            "motion_blur": {"amount": 0.5}}}),
    );
    let both = timed_post(&mut h);
    let names: Vec<&str> = both["passes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["name"].as_str().unwrap())
        .collect();
    assert!(names.contains(&"post.exposure_histogram"), "{both}");
    assert!(names.contains(&"post.dof_gather"), "{both}");
    // Motion blur (16.5) runs `post.*` passes too.
    assert!(names.contains(&"post.motion_blur_gather"), "{both}");
    assert_eq!(both["exposure"]["mode"], "auto", "{both}");
    let adapted = both["exposure"]["adapted_ev100"].as_f64().expect("adapted");
    let target = both["exposure"]["target_ev100"].as_f64().expect("target");
    assert!(
        (adapted - target).abs() < 1.0,
        "a primed capture is near its target: {both}"
    );
    let dof = &both["depth_of_field"];
    assert_eq!(dof["on"], true, "{both}");
    assert_eq!(dof["aperture"].as_f64(), Some(2.8f32 as f64), "{both}");
    assert_eq!(dof["focus_distance"], 3.5, "{both}");
}

#[test]
fn render_stats_reports_each_pass_in_perf_mode() {
    if !has_gpu() {
        return;
    }
    let render = RenderModule::new(
        Arc::new(common::open_device),
        Arc::new(concordia_testkit::shaders::shader_compiler()),
    )
    .with_perf_mode(true);
    let mut h = Harness::configured(render, None);
    h.cube_scene();
    h.ok("capture.screenshot", json!({"width": 320, "height": 180}));
    let mut frame = Value::Null;
    for _ in 0..100 {
        frame = h.ok("render.stats", json!({}))["frame"].clone();
        if frame["passes"].as_array().is_some_and(|p| !p.is_empty()) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert_eq!(frame["pass_timing"], "measured", "{frame}");
    let names: Vec<&str> = frame["passes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["name"].as_str().unwrap())
        .collect();
    // M8 8.13: the statistics' copies to the CPU are timed too, after the graph's passes.
    assert_eq!(
        names,
        [
            "lights.cluster",
            "forward",
            "tonemap",
            "readback",
            "stats.readback"
        ],
        "{frame}"
    );
    for pass in frame["passes"].as_array().unwrap() {
        assert!(pass["gpu_ms"].as_f64().unwrap() >= 0.0, "{pass}");
        assert!(pass["start_ms"].as_f64().unwrap() >= 0.0, "{pass}");
    }
}

/// An `Environment` on an entity without a `Transform` still lights a capture (agents add the
/// component to a bare entity).
#[test]
fn an_environment_without_a_transform_lights_captures() {
    let Some(mut h) = Harness::gpu() else { return };
    let hdr = "../../tests/fixtures/hdri/kloofendal_48d_partly_cloudy_puresky_512.hdr";
    std::fs::copy(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(hdr),
        h.dir.path().join("sky.hdr"),
    )
    .unwrap();
    let map = h.ok("asset.import", json!({"path": "sky.hdr"}))["id"].clone();
    h.cube_scene();
    let dark = h.ok("capture.screenshot", json!({"width": 64, "height": 64}));
    h.ok("entity.spawn", json!({"actor": "agent:test", "components": {
        "Environment": {"map": format!("asset:{}", map.as_str().unwrap()), "intensity": 40000.0},
    }}));
    let lit = h.ok("capture.screenshot", json!({"width": 64, "height": 64}));
    assert_ne!(
        dark["image"], lit["image"],
        "the environment changed the image"
    );
    // The play world (a copy of the edit world) is lit the same way.
    h.ok("sim.step", json!({"ticks": 1}));
    let play = h.ok(
        "capture.screenshot",
        json!({"width": 64, "height": 64, "world": "play"}),
    );
    assert_eq!(
        play["image"], lit["image"],
        "the play world shows the environment too"
    );
    // And so is the scene reopened from its file.
    h.ok("sim.stop", json!({}));
    h.ok("scene.save", json!({}));
    h.ok("scene.open", json!({"path": "scenes/test.scene.ron"}));
    let reopened = h.ok("capture.screenshot", json!({"width": 64, "height": 64}));
    assert_eq!(
        reopened["image"], lit["image"],
        "a loaded scene shows its environment"
    );
}

/// Coat over paint: two closures.
const CAR_PAINT: &str = r#"(
    nodes: {
        "base": Slab((base_color: (0.6, 0.1, 0.05, 1.0), roughness: 0.5)),
        "coat": Slab((base_color: (0.0, 0.0, 0.0, 1.0), roughness: 0.15, transmittance: (1.0, 1.0, 1.0))),
        "paint": Vertical(top: "coat", bottom: "base"),
    },
    root: "paint",
)
"#;

impl Harness {
    /// Writes and imports a material file; returns its `asset:` reference.
    fn material(&mut self, path: &str, text: &str) -> String {
        std::fs::write(self.dir.path().join(path), text).unwrap();
        let id = self.ok("asset.import", json!({"path": path}))["id"].clone();
        format!("asset:{}", id.as_str().unwrap())
    }

    /// A sphere wearing `material` in front of a camera, lit by the sun; returns the sphere's id.
    fn sphere_scene(&mut self, material: &str) -> Value {
        self.mesh_scene("builtin:mesh/sphere", material)
    }

    /// `mesh` wearing `material` in front of a camera, lit by the sun; returns the entity's id.
    fn mesh_scene(&mut self, mesh: &str, material: &str) -> Value {
        let sphere = self.ok("entity.spawn", json!({"actor": "agent:test", "components": {
            "Transform": {"translation": [0.0, 0.0, 0.0], "rotation": [0.0, 0.0, 0.0, 1.0], "scale": [1.5, 1.5, 1.5]},
            "MeshRenderer": {"mesh": mesh, "material": material},
        }}))["id"]
            .clone();
        self.ok("entity.spawn", json!({"actor": "agent:test", "components": {
            "Transform": {"translation": [0.0, 0.0, 0.0], "rotation": [-0.38, 0.2, 0.0, 0.9], "scale": [1.0, 1.0, 1.0]},
            "DirectionalLight": {},
        }}));
        self.ok("entity.spawn", json!({"actor": "agent:test", "components": {
            "Transform": {"translation": [0.0, 0.0, 3.0], "rotation": [0.0, 0.0, 0.0, 1.0], "scale": [1.0, 1.0, 1.0]},
            "Camera": reference_camera(),
        }}));
        sphere
    }

    fn capture(&mut self) -> Value {
        self.ok("capture.screenshot", json!({"width": 96, "height": 96}))["image"].clone()
    }
}

fn decode_png(image: &Value) -> Vec<u8> {
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(image["data_base64"].as_str().unwrap())
        .unwrap();
    let mut reader = png::Decoder::new(std::io::Cursor::new(bytes))
        .read_info()
        .unwrap();
    let mut rgba = vec![0; reader.output_buffer_size().unwrap()];
    reader.next_frame(&mut rgba).unwrap();
    rgba
}

#[test]
fn closure_budget_downgrades_gracefully_and_reports_it() {
    if !has_gpu() {
        return;
    }
    // The render thread logs, so the ring must see every thread (nextest runs one test per process).
    let ring = Arc::new(LogRing::new(std::num::NonZeroUsize::new(256).unwrap()));
    tracing::subscriber::set_global_default(tracing_subscriber::layer::SubscriberExt::with(
        tracing_subscriber::registry(),
        ring.layer(),
    ))
    .unwrap();
    let budget = ClosureBudget::new(1).unwrap();
    let factory: DeviceFactory = Arc::new(common::open_device);
    let mut h = Harness::configured(
        RenderModule::new(
            factory.clone(),
            Arc::new(concordia_testkit::shaders::shader_compiler()),
        )
        .with_closure_budget(Some(budget)),
        Some(ring),
    );
    let paint = h.material("paint.material.ron", CAR_PAINT);
    let (fitted, _) = fit_budget(&read_material(CAR_PAINT).unwrap(), budget).unwrap();
    let fitted = h.material("fitted.material.ron", &write_material(&fitted).unwrap());
    let sphere = h.sphere_scene(&paint);
    let downgraded = h.capture();

    let frame = h.ok("render.stats", json!({}))["frame"].clone();
    assert_eq!(frame["closure_budget"], 1, "{frame}");
    assert_eq!(
        frame["downgraded_materials"],
        json!([{
            "material": paint,
            "before": 2,
            "after": 1,
            "merges": [{"node": "paint", "kind": "vertical", "slabs": ["coat", "base"], "dropped": []}],
        }])
    );
    let records = h.ok("log.tail", json!({"level": "info"}))["records"].clone();
    let logged = records
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["message"] == "material simplified to fit the closure budget")
        .unwrap_or_else(|| panic!("a log record: {records}"));
    assert_eq!(logged["fields"]["material"], paint);
    assert_eq!(logged["fields"]["closures"], "2 -> 1");

    // Gracefully: the sphere is still lit, exactly as the fitted material draws it.
    let rgba = decode_png(&downgraded);
    let center = &rgba[(48 * 96 + 48) * 4..][..3];
    assert!(center.iter().any(|c| *c > 40), "lit: {center:?}");
    h.ok(
        "component.patch",
        json!({"actor": "agent:test", "entity": sphere,
        "component": "MeshRenderer", "patch": {"material": fitted}}),
    );
    assert_eq!(
        h.capture(),
        downgraded,
        "the downgrade is the fitted material"
    );
    let frame = h.ok("render.stats", json!({}))["frame"].clone();
    assert_eq!(frame["downgraded_materials"], json!([]), "{frame}");

    // At the platform's budget the coat is drawn as authored.
    let mut full = Harness::with(factory);
    let paint = full.material("paint.material.ron", CAR_PAINT);
    full.sphere_scene(&paint);
    assert_ne!(
        full.capture(),
        downgraded,
        "the downgrade changed the image"
    );
    let frame = full.ok("render.stats", json!({}))["frame"].clone();
    assert_eq!(frame["closure_budget"], 8, "{frame}");
}

/// The dominant channel (0 red, 1 green, 2 blue) at the capture's center.
fn center_channel(image: &Value) -> usize {
    let rgba = decode_png(image);
    let center = &rgba[(48 * 96 + 48) * 4..][..3];
    (0..3).max_by_key(|i| center[*i]).unwrap()
}

#[test]
fn a_saved_material_redraws_with_its_new_content() {
    let Some(mut h) = Harness::gpu() else {
        return;
    };
    let path = "tint.material.ron";
    let tint = h.material(
        path,
        "(base_color: (0.8, 0.05, 0.05, 1.0), metallic: 0.0, roughness: 0.6)\n",
    );
    h.sphere_scene(&tint);
    assert_eq!(center_channel(&h.capture()), 0, "red at first");

    let mut material = h.ok("material.get", json!({"path": path}))["material"].clone();
    material["nodes"]["surface"]["Slab"]["base_color"] = json!([0.05, 0.05, 0.8, 1.0]);
    h.ok(
        "material.set",
        json!({"path": path, "material": material, "actor": "agent:test"}),
    );
    assert_eq!(center_channel(&h.capture()), 2, "material.set redraws");

    std::fs::write(
        h.dir.path().join(path),
        "(base_color: (0.05, 0.8, 0.05, 1.0), metallic: 0.0, roughness: 0.6)\n",
    )
    .unwrap();
    h.ok("asset.import", json!({"path": path}));
    assert_eq!(center_channel(&h.capture()), 1, "a re-import redraws too");
}

/// A 1×1 RGBA PNG.
fn png_pixel(rgba: [u8; 4]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, 1, 1);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&rgba).unwrap();
    writer.finish().unwrap();
    out
}

#[test]
fn a_reimported_texture_redraws_with_its_new_pixels() {
    let Some(mut h) = Harness::gpu() else {
        return;
    };
    let path = "paint.png";
    std::fs::write(h.dir.path().join(path), png_pixel([220, 20, 20, 255])).unwrap();
    let texture = h.ok("asset.import", json!({"path": path}))["id"].clone();
    let material = h.material(
        "textured.material.ron",
        &format!(
            "(nodes: {{\"surface\": Slab((base_color_texture: Some(\"asset:{}\"), roughness: 0.6))}}, root: \"surface\")\n",
            texture.as_str().unwrap()
        ),
    );
    h.sphere_scene(&material);
    assert_eq!(center_channel(&h.capture()), 0, "red at first");

    std::fs::write(h.dir.path().join(path), png_pixel([20, 20, 220, 255])).unwrap();
    h.ok("asset.import", json!({"path": path}));
    assert_eq!(center_channel(&h.capture()), 2, "the new pixels show");
}

/// A glTF of one quad facing +Z, `[x0, x1] × [-1, 1]`, with normals.
fn quad_gltf(x0: f32, x1: f32) -> String {
    let mut bytes = Vec::new();
    for [x, y] in [[x0, -1.0], [x1, -1.0], [x1, 1.0], [x0, 1.0]] {
        [x, y, 0.0f32]
            .iter()
            .for_each(|v| bytes.extend(v.to_le_bytes()));
    }
    for _ in 0..4 {
        [0.0f32, 0.0, 1.0]
            .iter()
            .for_each(|v| bytes.extend(v.to_le_bytes()));
    }
    [0u16, 1, 2, 0, 2, 3]
        .iter()
        .for_each(|i| bytes.extend(i.to_le_bytes()));
    let data = base64::engine::general_purpose::STANDARD.encode(&bytes);
    json!({
        "asset": {"version": "2.0"},
        "buffers": [{"byteLength": bytes.len(), "uri": format!("data:application/octet-stream;base64,{data}")}],
        "bufferViews": [
            {"buffer": 0, "byteOffset": 0, "byteLength": 48},
            {"buffer": 0, "byteOffset": 48, "byteLength": 48},
            {"buffer": 0, "byteOffset": 96, "byteLength": 12},
        ],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": 4, "type": "VEC3", "min": [x0, -1.0, 0.0], "max": [x1, 1.0, 0.0]},
            {"bufferView": 1, "componentType": 5126, "count": 4, "type": "VEC3"},
            {"bufferView": 2, "componentType": 5123, "count": 6, "type": "SCALAR"},
        ],
        "meshes": [{"name": "Quad", "primitives": [{"attributes": {"POSITION": 0, "NORMAL": 1}, "indices": 2}]}],
        "nodes": [{"name": "Quad", "mesh": 0}],
        "scenes": [{"nodes": [0]}],
        "scene": 0,
    })
    .to_string()
}

#[test]
fn a_reimported_mesh_redraws_with_its_new_geometry() {
    let Some(mut h) = Harness::gpu() else {
        return;
    };
    let draw = |h: &mut Harness, gltf: &str| {
        std::fs::write(h.dir.path().join("quad.gltf"), gltf).unwrap();
        let id = h.ok("asset.import", json!({"path": "quad.gltf"}))["id"].clone();
        format!("asset:{}#mesh/Quad/0", id.as_str().unwrap())
    };
    let mesh = draw(&mut h, &quad_gltf(-1.0, 1.0));
    h.mesh_scene(&mesh, "builtin:material/default");
    let wide = h.capture();

    assert_eq!(draw(&mut h, &quad_gltf(-1.0, -0.5)), mesh, "same asset");
    let narrow = h.capture();
    assert_ne!(narrow, wide, "the new geometry shows");
    let mut fresh = Harness::gpu().unwrap();
    let mesh = draw(&mut fresh, &quad_gltf(-1.0, -0.5));
    fresh.mesh_scene(&mesh, "builtin:material/default");
    assert_eq!(narrow, fresh.capture(), "drawn as a fresh engine draws it");
}

/// `render.set_temporal` (session-scoped, M4 4.6) switches the temporal resolve: `render.stats`
/// reports what ran; a ratio other than 1.0, 1.5 or 2.0 is refused naming `/upscale`.
#[test]
fn render_set_temporal_switches_the_resolve_and_validates() {
    let Some(mut h) = Harness::gpu() else { return };
    h.cube_scene();
    let err = h
        .call(
            "render.set_temporal",
            json!({"backend": "own", "upscale": 1.3}),
        )
        .unwrap_err();
    assert_eq!(
        err.kind,
        concordia_api::ApiErrorKind::InvalidParams,
        "{err:?}"
    );
    assert_eq!(err.data.pointer.as_deref(), Some("/upscale"), "{err:?}");
    let set = h.ok(
        "render.set_temporal",
        json!({"backend": "own", "upscale": 1.5}),
    );
    assert_eq!(set, json!({"backend": "own", "upscale": 1.5}));
    h.ok("capture.screenshot", json!({"width": 300, "height": 180}));
    let temporal = h.ok("render.stats", json!({}))["frame"]["temporal"].clone();
    assert_eq!(temporal["backend"], "own", "{temporal}");
    assert_eq!(temporal["internal"], json!([200, 120]), "{temporal}");
    assert_eq!(temporal["output"], json!([300, 180]), "{temporal}");
    h.ok("render.set_temporal", json!({"backend": "off"}));
    h.ok("capture.screenshot", json!({"width": 300, "height": 180}));
    let temporal = h.ok("render.stats", json!({}))["frame"]["temporal"].clone();
    assert_eq!(temporal["backend"], "off", "{temporal}");
}

/// `render.set_shadows` (session-scoped, M4 4.7) switches the sun's shadows between `csm` and
/// `vsm`; `render.stats` `shadows` reports what was asked for and what ran; anything else is
/// refused naming `/technique`.
#[test]
fn render_set_shadows_switches_and_reports() {
    let Some(mut h) = Harness::gpu() else { return };
    h.ok("entity.spawn", json!({"actor": "agent:test", "components": {
        "Transform": {"translation": [0.0, -1.0, 0.0], "rotation": [0.0, 0.0, 0.0, 1.0], "scale": [10.0, 1.0, 10.0]},
        "MeshRenderer": {"mesh": "builtin:mesh/plane", "material": "builtin:material/default"},
    }}));
    h.ok("entity.spawn", json!({"actor": "agent:test", "components": {
        "Transform": {"translation": [0.0, 0.0, 0.0], "rotation": [-0.38, 0.2, 0.0, 0.9], "scale": [1.0, 1.0, 1.0]},
        "DirectionalLight": {"shadows": {}},
    }}));
    h.cube_scene();
    let err = h
        .call("render.set_shadows", json!({"technique": "rt"}))
        .unwrap_err();
    assert_eq!(
        err.kind,
        concordia_api::ApiErrorKind::InvalidParams,
        "{err:?}"
    );
    let set = h.ok("render.set_shadows", json!({"technique": "vsm"}));
    assert_eq!(set, json!({"technique": "vsm"}));
    h.ok("capture.screenshot", json!({"width": 160, "height": 90}));
    let shadows = h.ok("render.stats", json!({}))["frame"]["shadows"].clone();
    assert_eq!(shadows["requested"], "vsm", "{shadows}");
    let ran = shadows["technique"].as_str().unwrap();
    match common::device().is_some_and(|d| concordia_render::vsm::supported(d.caps()).is_ok()) {
        true => assert_eq!(ran, "vsm", "{shadows}"),
        false => assert!(shadows["reason"].is_string(), "{shadows}"),
    }
    h.ok("render.set_shadows", json!({"technique": "csm"}));
    h.ok("capture.screenshot", json!({"width": 160, "height": 90}));
    let shadows = h.ok("render.stats", json!({}))["frame"]["shadows"].clone();
    assert_eq!(shadows["technique"], "csm", "{shadows}");
}

/// `render.set_gi` takes Photon's `tier` (M9 9.9b): the result echoes it, `render.stats` `gi`
/// reports the tier asked for and the one that ran (with why they differ), and a bad tier is
/// refused naming `/tier`.
#[test]
fn render_set_gi_selects_a_tier_and_validates() {
    let Some(mut h) = Harness::gpu() else { return };
    h.cube_scene();
    let err = h
        .call(
            "render.set_gi",
            json!({"technique": "photon", "tier": "ultra"}),
        )
        .unwrap_err();
    assert_eq!(
        err.kind,
        concordia_api::ApiErrorKind::InvalidParams,
        "{err:?}"
    );
    assert_eq!(err.data.pointer.as_deref(), Some("/tier"), "{err:?}");
    let set = h.ok(
        "render.set_gi",
        json!({"technique": "photon", "tier": "medium"}),
    );
    assert_eq!(set["tier"], "medium", "{set}");
    h.ok("capture.screenshot", json!({"width": 64, "height": 64}));
    let gi = h.ok("render.stats", json!({}))["frame"]["gi"].clone();
    assert_eq!(gi["technique"], "photon", "{gi}");
    assert_eq!(gi["tier"], "medium", "{gi}");
    assert_eq!(gi["requested_tier"], "medium", "{gi}");
    h.ok(
        "render.set_gi",
        json!({"technique": "photon", "tier": "epic"}),
    );
    h.ok("capture.screenshot", json!({"width": 64, "height": 64}));
    let gi = h.ok("render.stats", json!({}))["frame"]["gi"].clone();
    assert_eq!(gi["requested_tier"], "epic", "{gi}");
    assert_ne!(gi["tier"], "epic", "hit shading isn't built: {gi}");
    let why = gi["tier_reason"].as_str().unwrap_or_default();
    assert!(why.contains("hit shading"), "{gi}");
    // Omitting the tier keeps it.
    let kept = h.ok("render.set_gi", json!({"technique": "photon"}));
    assert_eq!(kept["tier"], "epic", "{kept}");
}

/// With temporal on, a capture renders its still pose a whole jitter cycle from a fresh history
/// (its own), so it is converged and repeatable; `temporal_frames: 1` is one aliased frame.
#[test]
fn capture_screenshot_settles_temporal_history() {
    let Some(mut h) = Harness::gpu() else { return };
    h.cube_scene();
    h.ok(
        "render.set_temporal",
        json!({"backend": "own", "upscale": 1.0}),
    );
    let size = json!({"width": 160, "height": 90});
    let first = h.ok("capture.screenshot", size.clone())["image"].clone();
    let frame = h.ok("render.stats", json!({}))["frame"]["temporal"].clone();
    assert_eq!(frame["phase"], 7, "eight frames at 1.0×: {frame}");
    let again = h.ok("capture.screenshot", size)["image"].clone();
    assert_eq!(first, again, "a settled capture repeats");
    let single = h.ok(
        "capture.screenshot",
        json!({"width": 160, "height": 90, "temporal_frames": 1}),
    )["image"]
        .clone();
    assert_ne!(first, single, "one frame isn't converged");
    let frame = h.ok("render.stats", json!({}))["frame"]["temporal"].clone();
    assert_eq!(
        (frame["phase"].clone(), frame["reset"].clone()),
        (json!(0), json!(true))
    );
}

/// A capture can continue an offscreen view's temporal history instead of settling a fresh one
/// (`history`, M10 10.0: measuring a moving shadow's trail): its first frame is a fresh history's
/// single frame, the next frame builds on it (the jitter phase advances), and the main view's
/// own captures are unaffected; `history` with temporal off is one frame.
#[test]
fn capture_screenshot_can_continue_a_views_history() {
    let Some(mut h) = Harness::gpu() else { return };
    h.cube_scene();
    h.ok(
        "render.set_temporal",
        json!({"backend": "own", "upscale": 1.0}),
    );
    let shot = |h: &mut Harness, extra: Value| {
        let mut params = json!({"width": 160, "height": 90});
        params
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        let image = h.ok("capture.screenshot", params)["image"].clone();
        let t = h.ok("render.stats", json!({}))["frame"]["temporal"].clone();
        (image, t)
    };
    let (single, _) = shot(&mut h, json!({"temporal_frames": 1}));
    let (first, t) = shot(&mut h, json!({"history": 7}));
    assert_eq!(first, single, "a new history's first frame: {t}");
    assert_eq!(
        (t["phase"].clone(), t["reset"].clone()),
        (json!(0), json!(true))
    );
    let (second, t) = shot(&mut h, json!({"history": 7}));
    assert_ne!(second, first, "the second frame builds on the first: {t}");
    assert_eq!(
        (t["phase"].clone(), t["reset"].clone()),
        (json!(1), json!(false))
    );
    let (settled, _) = shot(&mut h, json!({}));
    let (again, _) = shot(&mut h, json!({}));
    assert_eq!(settled, again, "settled captures still repeat");
    let (third, t) = shot(&mut h, json!({"history": 7}));
    assert_eq!(t["phase"], 2, "the view's history was kept between: {t}");
    assert_ne!(third, second);
}

/// `history` with `temporal_frames` renders that many frames on the view (the phase advances by
/// each); `history: u64::MAX`, the settled captures' own view, is refused at `/history`.
#[test]
fn capture_screenshot_history_takes_temporal_frames_and_refuses_the_capture_view() {
    let Some(mut h) = Harness::gpu() else { return };
    h.cube_scene();
    h.ok(
        "render.set_temporal",
        json!({"backend": "own", "upscale": 1.0}),
    );
    let params = json!({"width": 160, "height": 90, "history": 3, "temporal_frames": 3});
    h.ok("capture.screenshot", params.clone());
    let t = h.ok("render.stats", json!({}))["frame"]["temporal"].clone();
    assert_eq!(t["phase"], 2, "three frames on a new history: {t}");
    h.ok("capture.screenshot", params);
    let t = h.ok("render.stats", json!({}))["frame"]["temporal"].clone();
    assert_eq!(t["phase"], 5, "three more: {t}");
    let refused = h
        .call(
            "capture.screenshot",
            json!({"width": 160, "height": 90, "history": u64::MAX}),
        )
        .unwrap_err();
    assert_eq!(
        refused.kind,
        concordia_api::ApiErrorKind::InvalidParams,
        "{refused:?}"
    );
    assert_eq!(
        refused.data.pointer.as_deref(),
        Some("/history"),
        "{refused:?}"
    );
}

/// A view of the cube scene from the front.
fn front_view() -> Value {
    json!({"eye": [0.0, 1.0, 6.0], "target": [0.0, 0.5, 0.0],
        "projection": {"Perspective": {"fov_y": 0.9, "near": 0.1, "far": 100.0}}})
}

/// Queued perf frames (M8 8.13) are all rendered, none coalesced, and each reports its passes by
/// `seq`, with no readback among them.
#[test]
fn perf_frames_are_all_rendered_and_reported_by_seq() {
    if !has_gpu() {
        return;
    }
    let render = RenderModule::new(
        Arc::new(common::open_device),
        Arc::new(concordia_testkit::shaders::shader_compiler()),
    )
    .with_perf_mode(true);
    let mut h = Harness::configured(render, None);
    h.cube_scene();
    for seq in 1..=12u64 {
        h.ok(
            "render.perf_frame",
            json!({"view": front_view(), "width": 320, "height": 180, "seq": seq}),
        );
    }
    let mut frames = Vec::new();
    // Software Vulkan first compiles the frames' pipelines, which takes a while.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while std::time::Instant::now() < deadline {
        let done = h.ok("render.perf_results", json!({}));
        frames.extend(done["frames"].as_array().unwrap().iter().cloned());
        if frames.len() >= 12 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let seqs: Vec<u64> = frames.iter().map(|f| f["seq"].as_u64().unwrap()).collect();
    assert_eq!(
        seqs,
        (1..=12).collect::<Vec<_>>(),
        "every frame, in order, once"
    );
    for f in &frames {
        assert!(f["error"].is_null(), "{f}");
        assert!(f["gpu_ms"].as_f64().is_some_and(|ms| ms > 0.0), "{f}");
        assert!(f["render_ms"].as_f64().is_some_and(|ms| ms > 0.0), "{f}");
        let names: Vec<&str> = f["passes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["name"].as_str().unwrap())
            .collect();
        assert!(names.contains(&"forward"), "{f}");
        assert!(!names.contains(&"readback"), "{f}");
    }
    let finished = frames.iter().map(|f| f["finished_ms"].as_f64().unwrap());
    assert!(finished.is_sorted(), "frames finish in order");
    let again = h.ok("render.perf_results", json!({}));
    assert_eq!(again["frames"], json!([]), "results are taken once");
}

/// Perf frames exist to be timed: without perf mode they are refused.
#[test]
fn perf_frame_needs_perf_mode() {
    let Some(mut h) = Harness::gpu() else { return };
    h.cube_scene();
    let err = h
        .call(
            "render.perf_frame",
            json!({"view": front_view(), "width": 320, "height": 180, "seq": 1}),
        )
        .unwrap_err();
    assert_eq!(
        err.kind,
        concordia_api::ApiErrorKind::InvalidParams,
        "{err:?}"
    );
    assert!(err.message.contains("perf_mode"), "{}", err.message);
}
