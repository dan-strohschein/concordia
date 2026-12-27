//! `material.preview` (M18 18.23, ADR-0385): a material on a built-in shape under a lighting
//! preset, rendered in the preview's own world, from a saved file or a draft.

mod common;

use std::sync::Arc;

use base64::Engine as _;
use concordia_api::{ApiErrorKind, Engine, EngineConfig, EngineModule};
use concordia_assets::AssetsModule;
use concordia_core::id::SessionId;
use concordia_render::RenderModule;
use serde_json::{Value, json};

struct Harness {
    engine: Engine,
    session: SessionId,
    dir: tempfile::TempDir,
}

impl Harness {
    /// An engine on the real GPU, or None (skip) without one unless required.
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
        Some(Self {
            engine,
            session,
            dir,
        })
    }

    fn call(&mut self, params: Value) -> Result<Value, concordia_api::ApiError> {
        self.engine.call(self.session, "material.preview", params)
    }

    /// The preview's pixels (RGBA8).
    fn pixels(&mut self, params: Value) -> Vec<u8> {
        let result = self
            .call(params)
            .unwrap_or_else(|e| panic!("material.preview: {e:?}"));
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(result["image"]["data_base64"].as_str().unwrap())
            .unwrap();
        let mut reader = png::Decoder::new(std::io::Cursor::new(bytes))
            .read_info()
            .unwrap();
        let mut rgba = vec![0; reader.output_buffer_size().unwrap()];
        reader.next_frame(&mut rgba).unwrap();
        rgba
    }
}

fn slab(base_color: [f32; 4], roughness: f32) -> Value {
    json!({"nodes": {"base": {"Slab": {"base_color": base_color, "roughness": roughness}}}, "root": "base"})
}

/// The pixel at the image's centre (the shape's middle).
fn centre(rgba: &[u8], side: usize) -> [u8; 3] {
    let i = (side / 2 * side + side / 2) * 4;
    [rgba[i], rgba[i + 1], rgba[i + 2]]
}

#[test]
fn a_draft_shows_on_the_sphere_and_a_changed_draft_shows_at_once() {
    let Some(mut h) = Harness::gpu() else { return };
    let red = h.pixels(json!({"material": slab([0.8, 0.05, 0.05, 1.0], 0.5), "width": 64, "height": 64, "frames": 1}));
    let [r, g, b] = centre(&red, 64);
    assert!(
        r > g.saturating_add(40) && r > b.saturating_add(40),
        "red: {r} {g} {b}"
    );
    // A new draft is never served from the render thread's cache.
    let blue = h.pixels(json!({"material": slab([0.05, 0.05, 0.8, 1.0], 0.5), "width": 64, "height": 64, "frames": 1}));
    let [r, _, b] = centre(&blue, 64);
    assert!(b > r.saturating_add(40), "blue: {r} {b}");
}

#[test]
fn a_saved_file_previews_and_every_shape_lighting_and_background_renders() {
    let Some(mut h) = Harness::gpu() else { return };
    let path = "materials/clay.material.ron";
    std::fs::create_dir_all(h.dir.path().join("materials")).unwrap();
    std::fs::write(
        h.dir.path().join(path),
        "(base_color: (0.7, 0.5, 0.3, 1.0), metallic: 0.0, roughness: 0.8)\n",
    )
    .unwrap();
    let mut seen = Vec::new();
    for (shape, lighting, background) in [
        ("sphere", "studio", "sky"),
        ("cube", "outdoor", "dark"),
        ("plane", "night", "checker"),
    ] {
        let rgba = h.pixels(json!({
            "path": path, "shape": shape, "lighting": lighting, "background": background,
            "width": 48, "height": 32, "frames": 1,
        }));
        assert_eq!(rgba.len(), 48 * 32 * 4);
        assert!(
            rgba.chunks(4).any(|p| p[..3] != rgba[..3]),
            "{shape}: not a flat image"
        );
        seen.push(rgba);
    }
    assert_ne!(seen[0], seen[1]);
    assert_ne!(seen[1], seen[2]);
}

#[test]
fn bad_previews_are_refused_with_where() {
    let Some(mut h) = Harness::gpu() else { return };
    let good = slab([0.5; 4], 0.5);
    for (params, at) in [
        (json!({"material": good, "width": 2048}), Some("/width")),
        (json!({"material": good, "pitch": 95.0}), Some("/pitch")),
        (
            json!({"material": good, "distance": 0.1}),
            Some("/distance"),
        ),
        (json!({"material": slab([0.5; 4], 3.0)}), None),
        (
            json!({"path": "materials/missing.material.ron"}),
            Some("/path"),
        ),
        (json!({}), None),
    ] {
        let err = h.call(params.clone()).unwrap_err();
        assert_eq!(err.kind, ApiErrorKind::InvalidParams, "{params}: {err:?}");
        if let Some(at) = at {
            assert_eq!(err.data.pointer.as_deref(), Some(at), "{params}");
        }
    }
    let unknown = h.call(json!({"material": good, "lighting": "disco"}));
    assert!(unknown.is_err());
}

#[test]
fn the_preview_leaves_the_open_scene_alone() {
    let Some(mut h) = Harness::gpu() else { return };
    let scene = json!({"path": "scenes/a.scene.ron", "name": "A", "actor": "agent:test"});
    h.engine.call(h.session, "scene.new", scene).unwrap();
    let before = h
        .engine
        .call(h.session, "query.run", json!({"with": ["Transform"]}))
        .unwrap();
    h.pixels(json!({"material": slab([0.5; 4], 0.5), "width": 16, "height": 16, "frames": 1}));
    let after = h
        .engine
        .call(h.session, "query.run", json!({"with": ["Transform"]}))
        .unwrap();
    assert_eq!(before, after);
}
