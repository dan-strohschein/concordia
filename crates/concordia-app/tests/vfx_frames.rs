//! Sparx end to end in a project with `[render]` (M11 11.11b): `render.stats` totals and
//! `vfx.stats` from the renderer's telemetry, a broken module edit that leaves frames and the
//! last good kernels running, and the save-to-visible reload time (reported, V10).

use std::time::{Duration, Instant};

use concordia_api::Engine;
use concordia_app::Project;
use concordia_assets::AssetDb;
use concordia_core::id::SessionId;
use serde_json::{Value, json};

const MODULE: &str = "assets/vfx/modules/tint.vfxmod.ron";
const SOURCE: &str = "assets/vfx/modules/tint.slang";
const EFFECT: &str = "assets/vfx/glow.vfx.ron";
const MATERIAL: &str = "assets/vfx/white.material.ron";

const TINT: &str = r#"ModuleDescriptor(doc: "Colors particles.", stages: [Spawn],
    writes: { "color": Float4, "size": Float2 },
    params: { "gain": (ty: F32, default: F32(1.0), doc: "A factor.") })"#;

fn tint(color: [f32; 3]) -> String {
    format!(
        "void tint(in TintReads r, inout TintWrites w, TintParams p, SparxCtx ctx)\n{{\n    w.color = float4({:?}, {:?}, {:?}, 1.0) * p.gain;\n    w.size = float2(3.0, 3.0);\n}}\n",
        color[0], color[1], color[2]
    )
}

/// The tint module with a compile error on line 3.
const BROKEN: &str = "void tint(in TintReads r, inout TintWrites w, TintParams p, SparxCtx ctx)\n{\n    w.color = missing_color;\n}\n";

fn effect(tint: &str, material: &str) -> String {
    format!(
        r#"Effect(version: 1, emitters: {{ "e": Emitter(capacity: 256,
            bounds: (min: (-3.0, -3.0, -3.0), max: (3.0, 3.0, 3.0)), spawn: [Rate(per_second: Lit(F32(120.0)))],
            spawn_stack: [(module: "builtin:vfx-module/init_lifetime", args: {{ "shortest": Lit(F32(0.25)), "longest": Lit(F32(0.25)) }}),
                          (module: "{tint}", args: {{}})],
            update_stack: [(module: "builtin:vfx-module/kill_by_age", args: {{}})],
            renderers: [Sprite(material: "{material}", blend: Additive, lighting: Unlit, facing: Camera, sort: None)]) }})"#
    )
}

/// Whether the project's device exists; without one, `CONCORDIA_REQUIRE_GPU=1` fails the test.
fn has_gpu() -> bool {
    let device = concordia_rhi_select::choose_from_env(Default::default())
        .ok()
        .map(concordia_rhi_select::new_headless);
    match device {
        Some(Ok(_)) => true,
        _ => {
            assert!(
                !concordia_testkit::gpu_required(),
                "CONCORDIA_REQUIRE_GPU=1 but no device"
            );
            false
        }
    }
}

struct Fx {
    engine: Engine,
    session: SessionId,
    dir: tempfile::TempDir,
    effect: String,
}

impl Fx {
    /// A project rendering one entity that plays the glow effect, in front of a camera.
    fn new(perf: bool) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let render = match perf {
            true => "[render]\nperf_mode = true\ngi = \"off\"\n",
            false => "[render]\ngi = \"off\"\n",
        };
        std::fs::write(
            dir.path().join("concordia.toml"),
            format!("[assets]\n\n[vfx]\n\n{render}"),
        )
        .unwrap();
        let mut config = Project::load(dir.path()).unwrap().engine_config().unwrap();
        config.deterministic_ids = Some(6);
        config.journal.sync = false;
        let mut engine = Engine::new(config).unwrap();
        let session = engine.open_session();
        let mut fx = Self {
            engine,
            session,
            dir,
            effect: String::new(),
        };
        fx.ok(
            "session.open",
            json!({"client": "vfx-frames", "actor": "agent:vfx"}),
        );
        fx.write(
            MATERIAL,
            "(base_color: (1.0, 1.0, 1.0, 1.0), metallic: 0.0, roughness: 0.7)\n",
        );
        let material = fx.import(MATERIAL);
        fx.write(MODULE, TINT);
        fx.write(SOURCE, &tint([1.0, 0.0, 0.0]));
        let module = fx.import(MODULE);
        fx.write(EFFECT, &effect(&module, &material));
        fx.effect = fx.import(EFFECT);
        fx.ok(
            "scene.new",
            json!({"path": "scenes/fx.scene.ron", "name": "Fx"}),
        );
        fx.ok(
            "entity.spawn",
            json!({"components": {
                "Transform": {"translation": [0.0, 0.0, 0.0], "rotation": [0.0, 0.0, 0.0, 1.0], "scale": [1.0, 1.0, 1.0]},
                "VfxEffect": {"effect": fx.effect},
            }}),
        );
        fx.ok(
            "entity.spawn",
            json!({"components": {
                "Transform": {"translation": [0.0, 0.0, 8.0], "rotation": [0.0, 0.0, 0.0, 1.0], "scale": [1.0, 1.0, 1.0]},
                "Camera": concordia_tests::post_pin::post_off(json!({"exposure_ev100": 0.0})),
            }}),
        );
        fx
    }

    fn ok(&mut self, method: &str, params: Value) -> Value {
        self.engine
            .call(self.session, method, params)
            .unwrap_or_else(|e| panic!("{method}: {e:?}"))
    }

    fn write(&self, rel: &str, text: &str) {
        let path = self.dir.path().join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn import(&mut self, rel: &str) -> String {
        format!(
            "asset:{}",
            self.ok("asset.import", json!({"path": rel}))["id"]
                .as_str()
                .unwrap()
        )
    }

    /// One tick, then a play-world capture: the frame simulates that tick's particle step.
    fn frame(&mut self) -> Value {
        self.ok("sim.step", json!({"ticks": 1}));
        self.ok(
            "capture.screenshot",
            json!({"world": "play", "width": 96, "height": 96}),
        )
    }

    /// The capture's centre pixel.
    fn centre(capture: &Value) -> [u8; 3] {
        use base64::Engine as _;
        let png = base64::engine::general_purpose::STANDARD
            .decode(capture["image"]["data_base64"].as_str().unwrap())
            .unwrap();
        let image = concordia_testkit::golden::RgbaImage::from_png(&png).unwrap();
        let (w, h) = (
            image.width() as usize,
            image.pixels().len() / 4 / image.width() as usize,
        );
        let at = ((h / 2) * w + w / 2) * 4;
        let p = image.pixels();
        [p[at], p[at + 1], p[at + 2]]
    }

    fn reported(&mut self, rel: &str) {
        let path = self.dir.path().join(rel);
        self.engine
            .state_mut::<AssetDb>()
            .unwrap()
            .on_files_changed(&[path]);
    }

    fn stats(&mut self) -> Value {
        self.ok("vfx.stats", json!({}))
    }
}

#[test]
fn render_stats_reports_vfx_totals() {
    if !has_gpu() {
        return;
    }
    let mut fx = Fx::new(false);
    // The edit world has no runtime, so no particles: no vfx totals.
    fx.ok(
        "capture.screenshot",
        json!({"world": "edit", "width": 32, "height": 32}),
    );
    let edit = fx.ok("render.stats", json!({}));
    assert!(edit["frame"]["vfx"].is_null(), "{edit:#}");
    for _ in 0..4 {
        fx.frame();
    }
    let stats = fx.ok("render.stats", json!({}));
    let vfx = &stats["frame"]["vfx"];
    assert_eq!(vfx["instances"], 1, "{stats:#}");
    assert_eq!(vfx["emitters"], 1);
    assert!(vfx["alive"].as_u64().unwrap() > 0, "{vfx}");
    assert_eq!(vfx["dropped"], 0);
    let frame = stats["frame"]["frame"].as_u64().unwrap();
    assert_eq!(
        vfx["counts_frame"].as_u64().unwrap() + 2,
        frame,
        "two frames late"
    );
    let schema = concordia_reflect::schema_for(
        <concordia_render::VfxFrameStats as concordia_reflect::Reflect>::type_info(),
    );
    insta::assert_json_snapshot!("vfx_frame_stats_schema", schema);
}

/// True if the test device times draws inside a render pass (Vulkan; not Apple GPUs).
fn times_draws() -> bool {
    concordia_rhi_select::choose_from_env(Default::default())
        .ok()
        .map(concordia_rhi_select::new_headless)
        .and_then(Result::ok)
        .is_some_and(|d| d.caps().timestamp_granularity.times_draws())
}

/// Perf mode times the particle draws like the passes: `gpu_us.draw` is present and positive in
/// `render.stats` and `vfx.stats`: timed in place where the device can (`draw_timing: measured`),
/// replayed in a pass of their own where it can't (`replayed`, M7 7.0b2); without perf mode all
/// three times are null and `off`.
#[test]
fn particle_draw_time_is_reported_in_perf_mode_only() {
    if !has_gpu() {
        return;
    }
    for perf in [false, true] {
        let mut fx = Fx::new(perf);
        for _ in 0..5 {
            fx.frame();
        }
        let render = fx.ok("render.stats", json!({}));
        let frame_gpu = &render["frame"]["vfx"]["gpu_us"];
        let stats = fx.stats();
        for (gpu, whole) in [(frame_gpu, &render), (&stats["gpu_us"], &stats)] {
            match (perf, times_draws()) {
                (false, _) => {
                    assert_eq!(gpu["draw_timing"], "off", "{whole:#}");
                    for k in ["simulate", "sort", "draw"] {
                        assert!(gpu[k].is_null(), "{k} without perf mode: {whole:#}");
                    }
                }
                (true, measured) => {
                    for k in ["simulate", "sort"] {
                        assert!(gpu[k].as_f64().is_some(), "{k} in perf mode: {whole:#}");
                    }
                    match measured {
                        true => {
                            assert_eq!(gpu["draw_timing"], "measured", "{whole:#}");
                            let draw = gpu["draw"].as_f64().unwrap_or(-1.0);
                            assert!(draw > 0.0, "the sprites drew: {whole:#}");
                        }
                        false => {
                            // M7 7.0b2: replayed in a pass of their own instead.
                            assert_eq!(gpu["draw_timing"], "replayed", "{whole:#}");
                            let draw = gpu["draw"].as_f64().unwrap_or(-1.0);
                            assert!(draw > 0.0, "the sprites drew: {whole:#}");
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn vfx_stats_reports_each_instance_from_the_telemetry() {
    if !has_gpu() {
        return;
    }
    let mut fx = Fx::new(false);
    let before = fx.stats();
    assert!(before["counts_frame"].is_null(), "{before:#}");
    for _ in 0..5 {
        fx.frame();
    }
    let stats = fx.stats();
    assert!(stats["counts_frame"].is_u64(), "{stats:#}");
    let instance = &stats["instances"][0];
    assert_eq!(instance["effect"], fx.effect.as_str());
    assert_eq!(instance["kernel_generation"], 1);
    assert_eq!(instance["reload"]["outcome"], "loaded");
    let e = &instance["emitters"][0];
    assert_eq!(e["name"], "e");
    assert_eq!(e["capacity"], 256);
    let n = |k: &str| e[k].as_u64().unwrap();
    assert!(n("alive") > 0, "{e}");
    assert_eq!(n("alive") + n("killed"), n("spawned"), "{e}");
    assert_eq!(e["dropped"], 0);
    let filtered = fx.ok(
        "vfx.stats",
        json!({"effect": "asset:0193c1d4-0000-7000-8000-000000000999"}),
    );
    assert_eq!(filtered["instances"], json!([]));
}

#[test]
fn broken_module_keeps_the_last_good_kernels_running() {
    if !has_gpu() {
        return;
    }
    let mut fx = Fx::new(false);
    for _ in 0..3 {
        fx.frame();
    }
    let c = Fx::centre(&fx.frame());
    assert!(
        u16::from(c[0]) > u16::from(c[1]) + 50,
        "the red tint shows: {c:?}"
    );
    let spawned = |s: &Value| {
        s["instances"][0]["emitters"][0]["spawned"]
            .as_u64()
            .unwrap()
    };
    let before = spawned(&fx.stats());

    fx.write(SOURCE, BROKEN);
    fx.reported(SOURCE);
    // Frames go on, drawn by the last good kernels.
    let mut last = Value::Null;
    for _ in 0..4 {
        last = fx.frame();
    }
    let c = Fx::centre(&last);
    assert!(
        u16::from(c[0]) > u16::from(c[1]) + 50,
        "still drawn red: {c:?}"
    );
    let stats = fx.stats();
    let instance = &stats["instances"][0];
    assert_eq!(instance["reload"]["outcome"], "failed", "{stats:#}");
    assert_eq!(instance["kernel_generation"], 1, "the last good kernels");
    let d = &instance["reload"]["diagnostics"][0];
    assert_eq!(d["location"]["file"], SOURCE, "{d}");
    assert_eq!(d["location"]["line"], 3);
    assert!(spawned(&stats) > before, "still simulating");
}

/// Reports (never asserts, V10) the time from saving a module to the change showing in a
/// capture: write, reported change, ticks and captures until the centre turns from red to green.
/// Provisional budget 2 s (`just perf-smoke`).
#[test]
#[ignore = "perf report: run with --ignored --nocapture"]
fn reload_to_visible_change_within_budget() {
    if !has_gpu() {
        return;
    }
    let mut fx = Fx::new(false);
    for _ in 0..3 {
        fx.frame();
    }
    let before = Fx::centre(&fx.frame());
    let start = Instant::now();
    fx.write(SOURCE, &tint([0.0, 1.0, 0.0]));
    fx.reported(SOURCE);
    let mut frames = 0;
    while start.elapsed() < Duration::from_secs(30) {
        frames += 1;
        // The sprites saturate red; the green tint shows as the green channel rising.
        let c = Fx::centre(&fx.frame());
        if u16::from(c[1]) >= u16::from(before[1]) + 40 {
            break;
        }
    }
    let took = start.elapsed();
    eprintln!(
        "reload_to_visible_change: {} ms over {frames} frames (provisional budget 2000 ms; reported, not asserted)",
        took.as_millis()
    );
}
