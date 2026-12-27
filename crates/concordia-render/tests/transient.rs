//! Transient assets on screen (M21 21.8, ADR-0440): a mesh, a material instance and a texture
//! made through the Engine API in headless play draw like imported ones; a range update moves
//! what is drawn; stopping play empties the registry and returns the GPU memory. GPU cases skip
//! without a GPU unless CONCORDIA_REQUIRE_GPU=1. Screenshots go to `target/m21/21.8/`.

mod common;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use base64::Engine as _;
use concordia_api::{Engine, EngineConfig, EngineModule};
use concordia_assets::AssetsModule;
use concordia_core::id::SessionId;
use concordia_render::RenderModule;
use serde_json::{Value, json};

const SIZE: u32 = 64;

struct Harness {
    engine: Engine,
    session: SessionId,
    entity: Value,
    _dir: tempfile::TempDir,
}

impl Harness {
    /// A camera at z = 4 looking down -z, a sun, and one cube entity at z = -4 (in the edit world).
    fn gpu() -> Option<Self> {
        if !common::has_device() {
            return None;
        }
        let dir = tempfile::tempdir().unwrap();
        let mut config = EngineConfig::new(dir.path());
        let modules: Vec<Arc<dyn EngineModule>> = vec![
            Arc::new(AssetsModule::new(dir.path())),
            Arc::new(RenderModule::new(
                Arc::new(common::open_device),
                Arc::new(concordia_testkit::shaders::shader_compiler()),
            )),
        ];
        config.modules = modules;
        let mut engine = Engine::new(config).unwrap();
        let session = engine.open_session();
        let mut h = Self {
            engine,
            session,
            entity: Value::Null,
            _dir: dir,
        };
        h.ok(
            "scene.new",
            json!({"path": "scenes/t.scene.ron", "name": "T", "actor": "agent:test"}),
        );
        h.ok("entity.spawn", json!({"actor": "agent:test", "components": {
            "Transform": {"translation": [0.0, 0.0, 4.0], "rotation": [0.0, 0.0, 0.0, 1.0], "scale": [1.0, 1.0, 1.0]},
            "Camera": serde_json::to_value(concordia_render::Camera::reference()).unwrap(),
        }}));
        h.ok("entity.spawn", json!({"actor": "agent:test", "components": {
            "Transform": {"translation": [0.0, 0.0, 0.0], "rotation": [-0.38, 0.0, 0.0, 0.92], "scale": [1.0, 1.0, 1.0]},
            "DirectionalLight": {},
        }}));
        h.entity = h.ok("entity.spawn", json!({"actor": "agent:test", "components": {
            "Transform": {"translation": [0.0, 0.0, -4.0], "rotation": [0.0, 0.0, 0.0, 1.0], "scale": [1.0, 1.0, 1.0]},
            "MeshRenderer": {"mesh": "builtin:mesh/cube", "material": "builtin:material/default"},
        }}))["id"]
            .clone();
        Some(h)
    }

    fn ok(&mut self, method: &str, params: Value) -> Value {
        self.engine
            .call(self.session, method, params)
            .unwrap_or_else(|e| panic!("{method}: {e:?}"))
    }

    fn create(&mut self, asset: Value) -> String {
        let made = self.ok(
            "asset.transient_create",
            json!({"asset": asset, "actor": "agent:test"}),
        );
        made["reference"].as_str().unwrap().to_owned()
    }

    fn update(&mut self, reference: &str, update: Value) {
        self.ok(
            "asset.transient_update",
            json!({"reference": reference, "update": update, "actor": "agent:test"}),
        );
    }

    /// The world's RGBA8 pixels, saved as `target/m21/21.8/<name>.png`.
    fn capture(&mut self, world: &str, name: &str) -> Vec<u8> {
        let shot = self.ok(
            "capture.screenshot",
            json!({"width": SIZE, "height": SIZE, "world": world}),
        );
        let png = base64::engine::general_purpose::STANDARD
            .decode(shot["image"]["data_base64"].as_str().unwrap())
            .unwrap();
        let out = screenshots();
        std::fs::create_dir_all(&out).unwrap();
        std::fs::write(out.join(format!("{name}.png")), &png).unwrap();
        let mut reader = png::Decoder::new(std::io::Cursor::new(png))
            .read_info()
            .unwrap();
        let mut rgba = vec![0; reader.output_buffer_size().unwrap()];
        reader.next_frame(&mut rgba).unwrap();
        rgba
    }

    /// The GPU memory the renderer had allocated during its last frame.
    fn gpu_bytes(&mut self) -> u64 {
        let frame = &self.ok("render.stats", json!({}))["frame"];
        frame["memory_bytes"]
            .as_u64()
            .expect("the device reports allocated bytes")
    }
}

fn screenshots() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/m21/21.8")
}

/// A `w`×`h` quad on the z = 0 plane, its lower-left corner at (x, y).
fn quad(x: f32, y: f32, w: f32, h: f32) -> Vec<[f32; 3]> {
    vec![
        [x, y, 0.0],
        [x + w, y, 0.0],
        [x + w, y + h, 0.0],
        [x, y + h, 0.0],
    ]
}

/// Red pixels (the texture's colour, drawn unlit) in the left and right halves.
fn red_halves(rgba: &[u8]) -> (usize, usize) {
    let mut halves = (0, 0);
    for (i, p) in rgba.as_chunks::<4>().0.iter().enumerate() {
        let red = p[0] > 60
            && u16::from(p[0]) > 2 * u16::from(p[1])
            && u16::from(p[0]) > 2 * u16::from(p[2]);
        if red {
            match (i as u32 % SIZE) < SIZE / 2 {
                true => halves.0 += 1,
                false => halves.1 += 1,
            }
        }
    }
    halves
}

fn red_texture(side: u32) -> Value {
    let texels = [255u8, 0, 0, 255].repeat((side * side) as usize);
    json!({"Texture": {
        "width": side, "height": side, "format": "Rgba8Srgb",
        "data_base64": base64::engine::general_purpose::STANDARD.encode(texels),
    }})
}

#[test]
fn transient_assets_draw_update_and_are_freed_when_play_stops() {
    let Some(mut h) = Harness::gpu() else { return };
    h.capture("edit", "edit-before");
    let before = h.gpu_bytes();

    h.ok("sim.step", json!({"ticks": 1}));
    let texture = h.create(red_texture(1024));
    let material = h.create(json!({"Material": {
        "parent": "builtin:material/default",
        "parameters": {"unlit": true, "surface.base_color": [1.0, 1.0, 1.0, 1.0], "surface.base_color_texture": texture},
    }}));
    let mesh = h.create(json!({"Mesh": {
        "positions": quad(-1.5, -0.5, 1.0, 1.0),
        "uv0": [[0, 1], [1, 1], [1, 0], [0, 0]],
        "indices": [0, 1, 2, 0, 2, 3],
    }}));
    let renderer = json!({"mesh": mesh, "material": material});
    h.ok(
        "component.set",
        json!({"actor": "agent:test", "entity": h.entity, "world": "play",
        "component": "MeshRenderer", "value": renderer}),
    );
    h.ok("component.set", json!({"actor": "agent:test", "entity": h.entity, "world": "play",
        "component": "Transform", "value": {"translation": [0.0, 0.0, 0.0], "rotation": [0.0, 0.0, 0.0, 1.0], "scale": [1.0, 1.0, 1.0]}}));
    let (left, right) = red_halves(&h.capture("play", "play-left"));
    assert!(
        left > 40 && right == 0,
        "the quad draws on the left: {left} | {right}"
    );
    let playing = h.gpu_bytes();
    assert!(
        playing >= before + (4 << 20),
        "the 4 MiB texture is resident: {before} → {playing}"
    );

    // A range update (positions only) moves the quad right; only those bytes are copied.
    h.update(
        &mesh,
        json!({"MeshRange": {"first_vertex": 0, "positions": quad(0.5, -0.5, 1.0, 1.0)}}),
    );
    let (left, right) = red_halves(&h.capture("play", "play-right"));
    assert!(
        left == 0 && right > 40,
        "the quad moved right: {left} | {right}"
    );

    // A region update of the texture and a material change re-send those whole.
    let green =
        base64::engine::general_purpose::STANDARD.encode([0u8, 255, 0, 255].repeat(1024 * 1024));
    h.update(&texture, json!({"TextureRegion": {"x": 0, "y": 0, "width": 1024, "height": 1024, "data_base64": green}}));
    let (left, right) = red_halves(&h.capture("play", "play-green"));
    assert_eq!((left, right), (0, 0), "the texture turned green");

    // Stopping play drops the registry and frees the GPU copies (after the frames using them).
    h.ok("sim.stop", json!({}));
    let list = h.ok("asset.transient_list", json!({}));
    assert_eq!(list["assets"], json!([]));
    h.capture("edit", "edit-after");
    h.capture("edit", "edit-after-2");
    let after = h.gpu_bytes();
    assert!(
        after + (3 << 20) < playing,
        "GPU memory returned: {playing} → {after}"
    );
}

#[test]
fn releasing_a_drawn_asset_frees_it_and_a_frame_drawing_it_names_it() {
    let Some(mut h) = Harness::gpu() else { return };
    h.ok("sim.step", json!({"ticks": 1}));
    let mesh = h.create(
        json!({"Mesh": {"positions": quad(-0.5, -0.5, 1.0, 1.0), "indices": [0, 1, 2, 0, 2, 3]}}),
    );
    let renderer = json!({"mesh": mesh, "material": "builtin:material/default"});
    h.ok(
        "component.set",
        json!({"actor": "agent:test", "entity": h.entity, "world": "play",
        "component": "MeshRenderer", "value": renderer}),
    );
    let lit = |rgba: &[u8]| {
        rgba.as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[..3].iter().any(|&c| c > 20))
            .count()
    };
    let before = lit(&h.capture("play", "release-before"));
    assert!(before > 30, "the transient quad is drawn: {before}");
    h.ok(
        "asset.transient_release",
        json!({"reference": mesh, "actor": "agent:test"}),
    );
    let refused = h
        .engine
        .call(
            h.session,
            "capture.screenshot",
            json!({"width": SIZE, "height": SIZE, "world": "play"}),
        )
        .unwrap_err();
    assert!(
        refused.message.contains(&mesh),
        "the released mesh is named: {refused:?}"
    );
    // Pointing the entity elsewhere draws again.
    h.ok("component.set", json!({"actor": "agent:test", "entity": h.entity, "world": "play",
        "component": "MeshRenderer", "value": {"mesh": "builtin:mesh/cube", "material": "builtin:material/default"}}));
    h.capture("play", "release-after");
}

/// Releasing a transient mesh that Photon GI holds drops it from GI too (M21 21.8): frames after
/// the release render, and Photon names the released mesh neither missing nor stale.
#[test]
fn releasing_a_mesh_photon_holds_drops_it_from_gi() {
    let Some(mut h) = Harness::gpu() else { return };
    h.ok("render.set_gi", json!({"technique": "photon"}));
    h.ok("sim.step", json!({"ticks": 1}));
    let mesh = h.create(
        json!({"Mesh": {"positions": quad(-0.5, -0.5, 1.0, 1.0), "indices": [0, 1, 2, 0, 2, 3]}}),
    );
    h.ok("component.set", json!({"actor": "agent:test", "entity": h.entity, "world": "play",
        "component": "MeshRenderer", "value": {"mesh": mesh, "material": "builtin:material/default"}}));
    h.capture("play", "gi-before-release");
    assert_eq!(
        h.ok("render.stats", json!({}))["frame"]["gi"]["technique"],
        "photon"
    );
    h.ok("component.set", json!({"actor": "agent:test", "entity": h.entity, "world": "play",
        "component": "MeshRenderer", "value": {"mesh": "builtin:mesh/cube", "material": "builtin:material/default"}}));
    h.ok(
        "asset.transient_release",
        json!({"reference": mesh, "actor": "agent:test"}),
    );
    for frame in 0..3 {
        h.capture("play", &format!("gi-after-release-{frame}"));
    }
    let photon = h.ok("render.stats", json!({}))["frame"]["gi"]["photon"].clone();
    let named = |list: &Value| {
        list.as_array()
            .is_some_and(|l| l.iter().any(|r| r.as_str() == Some(mesh.as_str())))
    };
    assert!(
        !named(&photon["missing"]) && !named(&photon["stale"]),
        "Photon holds nothing of the released mesh: {photon}"
    );
}

/// Performance (M21 21.8): 1,000 small meshes made through the API, then a 10,000-vertex mesh
/// updated and drawn every frame. Budgets are generous for debug builds; numbers are printed.
#[test]
fn perf_smoke_transient_render() {
    let Some(mut h) = Harness::gpu() else { return };
    h.ok("sim.step", json!({"ticks": 1}));
    let small =
        json!({"Mesh": {"positions": quad(0.0, 0.0, 1.0, 1.0), "indices": [0, 1, 2, 0, 2, 3]}});
    let start = Instant::now();
    for _ in 0..1000 {
        h.create(small.clone());
    }
    let create = start.elapsed();

    let n = 100usize;
    let grid = |z: f32| -> Vec<[f32; 3]> {
        (0..n * n)
            .map(|i| [(i % n) as f32 / 50.0 - 1.0, (i / n) as f32 / 50.0 - 1.0, z])
            .collect()
    };
    let indices: Vec<u32> = (0..n - 1)
        .flat_map(|y| (0..n - 1).map(move |x| (y * n + x) as u32))
        .flat_map(|i| {
            [
                i,
                i + 1,
                i + n as u32,
                i + 1,
                i + n as u32 + 1,
                i + n as u32,
            ]
        })
        .collect();
    let mesh = h.create(json!({"Mesh": {"positions": grid(0.0), "indices": indices}}));
    h.ok("component.set", json!({"actor": "agent:test", "entity": h.entity, "world": "play",
        "component": "MeshRenderer", "value": {"mesh": mesh, "material": "builtin:material/default"}}));
    h.ok("component.set", json!({"actor": "agent:test", "entity": h.entity, "world": "play",
        "component": "Transform", "value": {"translation": [0.0, 0.0, 0.0], "rotation": [0.0, 0.0, 0.0, 1.0], "scale": [1.0, 1.0, 1.0]}}));
    h.capture("play", "perf-first");
    let frames = 20u32;
    let (mut update, mut frame) = (std::time::Duration::ZERO, std::time::Duration::ZERO);
    for f in 0..frames {
        let range = json!({"MeshRange": {"positions": grid(f as f32 * 0.01)}});
        let start = Instant::now();
        h.update(&mesh, range);
        update += start.elapsed();
        let start = Instant::now();
        h.ok(
            "capture.screenshot",
            json!({"width": SIZE, "height": SIZE, "world": "play"}),
        );
        frame += start.elapsed();
    }
    let (update, frame) = (update / frames, frame / frames);
    eprintln!(
        "transient render perf: 1,000 meshes made through the API in {create:?}; a 10,000-vertex range update takes {update:?} (API, JSON included) and the frame drawing it {frame:?}"
    );
    let (create_ms, update_ms, frame_ms) = match cfg!(debug_assertions) {
        true => (20_000, 1_000, 5_000),
        false => (2_000, 50, 500),
    };
    assert!(create.as_millis() < create_ms, "{create:?}");
    assert!(update.as_millis() < update_ms, "{update:?}");
    assert!(frame.as_millis() < frame_ms, "{frame:?}");
}

/// RGBA8 texels of a `side`² texture all of one colour, base64 (for `data_base64`).
fn solid(side: u32, rgba: [u8; 4]) -> String {
    base64::engine::general_purpose::STANDARD.encode(rgba.repeat((side * side) as usize))
}

impl Harness {
    /// Makes an unlit material on a `side`² red texture and draws it on a quad filling the
    /// middle of the view; returns the texture's reference.
    fn textured_quad(&mut self, side: u32) -> String {
        self.ok("sim.step", json!({"ticks": 1}));
        let texture = self.create(red_texture(side));
        let material = self.create(json!({"Material": {
            "parent": "builtin:material/default",
            "parameters": {"unlit": true, "surface.base_color": [1.0, 1.0, 1.0, 1.0], "surface.base_color_texture": texture},
        }}));
        let mesh = self.create(json!({"Mesh": {
            "positions": quad(-1.0, -1.0, 2.0, 2.0),
            "uv0": [[0, 1], [1, 1], [1, 0], [0, 0]],
            "indices": [0, 1, 2, 0, 2, 3],
        }}));
        self.ok(
            "component.set",
            json!({"actor": "agent:test", "entity": self.entity, "world": "play",
            "component": "MeshRenderer", "value": {"mesh": mesh, "material": material}}),
        );
        self.ok("component.set", json!({"actor": "agent:test", "entity": self.entity, "world": "play",
            "component": "Transform", "value": {"translation": [0.0, 0.0, 0.0], "rotation": [0.0, 0.0, 0.0, 1.0], "scale": [1.0, 1.0, 1.0]}}));
        texture
    }

    /// Bytes of asset data the last frame uploaded.
    fn asset_upload_bytes(&mut self) -> u64 {
        self.ok("render.stats", json!({}))["frame"]["asset_upload_bytes"]
            .as_u64()
            .expect("the frame reports its asset uploads")
    }
}

/// The pixel is clearly of colour `channel` (0 red, 1 green; the texture's, drawn unlit).
fn tinted(p: &[u8; 4], channel: usize) -> bool {
    let c = u16::from(p[channel]);
    c > 60 && (0..3).all(|k| k == channel || c > 2 * u16::from(p[k]))
}

/// Red, then green, pixels inside and outside the image's top-left quarter.
fn quarters(rgba: &[u8]) -> [(usize, usize); 2] {
    let mut counts = [(0, 0); 2];
    for (i, p) in rgba.as_chunks::<4>().0.iter().enumerate() {
        let (x, y) = (i as u32 % SIZE, i as u32 / SIZE);
        let top_left = x < SIZE / 2 && y < SIZE / 2;
        for (channel, count) in counts.iter_mut().enumerate() {
            match (tinted(p, channel), top_left) {
                (true, true) => count.0 += 1,
                (true, false) => count.1 += 1,
                _ => {}
            }
        }
    }
    counts
}

#[test]
fn texture_region_update_changes_only_its_pixels_and_uploads_only_the_region() {
    let Some(mut h) = Harness::gpu() else { return };
    let texture = h.textured_quad(64);
    let [red, green] = quarters(&h.capture("play", "region-before"));
    assert!(
        red.0 > 40 && red.1 > 120 && green == (0, 0),
        "the red quad fills the middle: red {red:?}, green {green:?}"
    );
    h.capture("play", "region-idle");
    assert_eq!(
        h.asset_upload_bytes(),
        0,
        "nothing changed, nothing uploaded"
    );

    // The texture's top-left quarter turns green (v = 0 is the quad's top).
    let green_texels = solid(32, [0, 255, 0, 255]);
    h.update(&texture, json!({"TextureRegion": {"x": 0, "y": 0, "width": 32, "height": 32, "data_base64": green_texels}}));
    let [red_after, green_after] = quarters(&h.capture("play", "region-after"));
    assert_eq!(
        h.asset_upload_bytes(),
        32 * 32 * 4,
        "only the region's texels were uploaded"
    );
    assert!(
        green_after.0 > 40 && green_after.1 == 0,
        "green only in the top-left quarter: {green_after:?}"
    );
    assert_eq!(
        red_after.1, red.1,
        "red outside the top-left quarter is untouched"
    );
    assert_eq!(red_after.0, 0, "the region replaced all red there");
}

/// Performance (M21 21.8): a 16×16 region of a 1024×1024 texture uploads at most 1/100 of
/// what replacing the texture whole does.
#[test]
fn perf_texture_region_upload_is_a_hundredth_of_the_whole() {
    let Some(mut h) = Harness::gpu() else { return };
    let texture = h.textured_quad(1024);
    h.capture("play", "perf-region-first");
    let start = Instant::now();
    let green = solid(16, [0, 255, 0, 255]);
    h.update(&texture, json!({"TextureRegion": {"x": 500, "y": 500, "width": 16, "height": 16, "data_base64": green}}));
    h.capture("play", "perf-region");
    let region_time = start.elapsed();
    let region = h.asset_upload_bytes();
    let start = Instant::now();
    let blue = solid(1024, [0, 0, 255, 255]);
    h.update(&texture, json!({"Texture": {"width": 1024, "height": 1024, "format": "Rgba8Srgb", "data_base64": blue}}));
    h.capture("play", "perf-whole");
    let whole_time = start.elapsed();
    let whole = h.asset_upload_bytes();
    eprintln!(
        "transient texture uploads: a 16×16 region {region} bytes ({region_time:?} with its frame), the whole 1024×1024 {whole} bytes ({whole_time:?})"
    );
    assert_eq!(region, 16 * 16 * 4, "the region's texels alone");
    assert!(whole >= 1024 * 1024 * 4, "the whole texture: {whole}");
    assert!(
        region * 100 <= whole,
        "region {region} bytes against whole {whole}"
    );
}
