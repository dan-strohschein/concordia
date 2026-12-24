//! Render targets drawn on the GPU (M21 21.57, ADR-0492; Unreal's `UTextureRenderTarget2D` and
//! `DrawMaterialToRenderTarget`). With `GpuDraws` in the play world a script's `DrawMaterial` is
//! queued, not painted; the renderer runs it as a full-screen pass into the target's texture at
//! its next frame, so targets up to 4096² ping-pong at frame rate.
//!
//! - **2048²:** a gradient drawn into a 2048 × 2048 target reads back red = u.
//! - **Ping-pong:** `feedback` (red = prev.red / 2 + u / 2, green = v) drawn A → B → A … over
//!   several frames matches the CPU painter (the oracle) within 2/255 a channel at 64².
//! - **Bound:** an unlit cube whose material instance's base colour texture is a target drawn a
//!   flat colour shows it in the same frame.
//! - **Over the limit:** a 4097-wide target is refused before anything is queued.
//! - **RGBA16F (M21 21.62; Unreal's `RTF_RGBA16f`):** the same ping-pong in half-float targets
//!   matches the CPU painter within 2e-3 a channel, and both keep a decay an RGBA8 target rounds
//!   away (the field holds values between 8-bit steps).
//! - **Canvas items (M21 21.59):** a translated Godot `canvas_item` shader stamping an array of
//!   sources in a loop over the previous field draws on the GPU; a straight-line one matches
//!   the CPU painter (its stand-in); a `sampler3D` reads a packed volume across its slices.
//! - **Widget boxes (M21 21.61):** a looping canvas shader (which the CPU stand-in can't follow)
//!   filling a widget's box is drawn by the GPU and matches a render-target draw of the same
//!   material within 1/255 a channel.
//! - **Post-process (M21 21.61):** a canvas shader reading the screen, switched on by a widget,
//!   runs over the scene before tone mapping: swapping red and green swaps the cleared scene's.
//!
//! - **After tone mapping (M21 21.86; Unreal's After Tonemapping blendable, Godot's 2D canvas):**
//!   a canvas shader greying and halving the screen works on the tonemapped, display-encoded
//!   frame as Godot's `hint_screen_texture` sees it, within 2/255 a channel.
//!
//! GPU cases skip without a GPU unless CONCORDIA_REQUIRE_GPU=1.

mod common;

use std::collections::BTreeMap;
use std::sync::Arc;

use common::{M1, Scene, pixel, renderer};
use concordia_assets::transient::apply_script_assets;
use concordia_assets::{
    AssetRef, AssetSource, Builtin, BuiltinAsset, GpuDraws, Material, MeshData, Painter,
    TextureData, TransientRef, TransientSession, read_material,
};
use concordia_core::math::{Quat, Vec3};
use concordia_core::transient::{TransientId, TransientKind};
use concordia_render::{Camera, Msaa, Projection, Renderer, Tonemap};
use concordia_script_protocol::asset::{
    AssetCommand, AssetOp, Param, PixelFormat, StampRect, TextureImage,
};
use concordia_script_protocol::{AssetQueue, QueuedAsset};
use concordia_terra::World;
use concordia_ui::UiPainter;

const GRADIENT: &str = "asset:0193c1d4-0000-7000-8000-0000000057a0";
const FEEDBACK: &str = "asset:0193c1d4-0000-7000-8000-0000000057a1";
const SOLID: &str = "asset:0193c1d4-0000-7000-8000-0000000057a2";
const SHOW: &str = "asset:0193c1d4-0000-7000-8000-0000000057a3";
const ADVECT: &str = "asset:0193c1d4-0000-7000-8000-0000000057a4";
const TINTED: &str = "asset:0193c1d4-0000-7000-8000-0000000057a5";
const VOLUME: &str = "asset:0193c1d4-0000-7000-8000-0000000057a6";
const LOOPED: &str = "asset:0193c1d4-0000-7000-8000-0000000057a7";
const SWAPPED: &str = "asset:0193c1d4-0000-7000-8000-0000000057a8";
const MURK: &str = "asset:0193c1d4-0000-7000-8000-0000000057a9";
const PRINT: &str = "asset:0193c1d4-0000-7000-8000-0000000057aa";

/// A footprint brush (M21 21.111): red fading out from the stamp's centre, its alpha too.
const PRINT_RON: &str = r#"(
    nodes: { "fill": Slab(()) },
    root: "fill",
    domain: Ui,
    shader: (
        nodes: {
            "uv": (op: "input.uv0"),
            "split": (op: "vector.split", inputs: { "v": Link("uv", "out") }),
            "a": (op: "math.mul", inputs: { "a": Link("split", "x"), "b": Link("split", "y") }),
            "rgba": (op: "vector.combine", inputs: { "x": Value(Float(1.0)), "y": Link("split", "y"), "w": Link("a", "out") }),
        },
        drives: { "fill.base_color": Link("rgba", "xyzw") },
    ),
)"#;

/// A soul-murk-like overlay: half way to grey (Rec. 601 weights), then halved.
const MURK_GDSHADER: &str = "shader_type canvas_item;
uniform sampler2D screen : hint_screen_texture, filter_linear;
void fragment() {
    vec3 s = texture(screen, SCREEN_UV).rgb;
    float grey = dot(s, vec3(0.299, 0.587, 0.114));
    COLOR = vec4(mix(s, vec3(grey), 0.5) * 0.5, 1.0);
}
";

/// A full-screen overlay reading the screen: red and green swapped.
const SWAPPED_GDSHADER: &str = "shader_type canvas_item;
uniform sampler2D screen : hint_screen_texture, filter_linear;
void fragment() {
    vec3 s = texture(screen, SCREEN_UV).rgb;
    COLOR = vec4(s.g, s.r, s.b, 1.0);
}
";

/// A loop the CPU stand-in can't follow: red sums u in four steps, times the tint.
const LOOPED_GDSHADER: &str = "shader_type canvas_item;
void fragment() {
    float s = 0.0;
    for (int i = 0; i < 4; i++) {
        s += UV.x * 0.25;
    }
    COLOR = vec4(s, UV.y, 0.5, 1.0) * COLOR;
}
";

/// A feedback step in the reference port's manner: half the previous field, plus sources stamped
/// in a loop; green = v.
const ADVECT_GDSHADER: &str = "shader_type canvas_item;
render_mode unshaded, blend_disabled;
uniform sampler2D previous : repeat_disable;
const int MAX_SOURCES = 4;
uniform vec4 sources[MAX_SOURCES];
uniform int source_count = 0;
void fragment() {
    vec4 prev = texture(previous, UV);
    float stamp = 0.0;
    for (int i = 0; i < MAX_SOURCES; i++) {
        if (i >= source_count) {
            break;
        }
        vec4 src = sources[i];
        if (distance(UV, src.xy) < src.z) {
            stamp = 1.0;
            break;
        }
    }
    COLOR = vec4(max(prev.r * 0.5, stamp), UV.y, 0.0, 1.0);
}
";

/// Straight-line code the CPU stand-in follows: the UV, scaled by the tint.
const TINTED_GDSHADER: &str = "shader_type canvas_item;
uniform float scale = 0.5;
void fragment() {
    COLOR = vec4(UV.x, UV.y * scale, 0.25, 1.0) * COLOR;
}
";

/// A volume read at depth `depth`.
const VOLUME_GDSHADER: &str = "shader_type canvas_item;
uniform sampler3D vol : repeat_enable;
uniform float depth = 0.0;
void fragment() {
    COLOR = vec4(texture(vol, vec3(UV, depth)).rgb, 1.0);
}
";

/// A translated canvas-item shader's material.
fn canvas_material(code: &str) -> Material {
    use concordia_import_godot::shader::translate::{Nearest, Outcome, translate};
    let t = translate(code, "res://t.gdshader", &|_| None, &Nearest::default());
    match t.outcome {
        Outcome::Slang(s) => s.material().unwrap(),
        other => panic!("not translated: {other:?}\n{:#?}", t.notes),
    }
}

/// Red = u, opaque.
const GRADIENT_RON: &str = r#"(
    nodes: { "fill": Slab(()) },
    root: "fill",
    domain: Ui,
    shader: (
        nodes: {
            "uv": (op: "input.uv0"),
            "split": (op: "vector.split", inputs: { "v": Link("uv", "out") }),
            "rgba": (op: "vector.combine", inputs: { "x": Link("split", "x"), "w": Value(Float(1.0)) }),
        },
        drives: { "fill.base_color": Link("rgba", "xyzw") },
    ),
)"#;

/// Red = `prev`'s red / 2 + u / 2, green = v, opaque.
const FEEDBACK_RON: &str = r#"(
    nodes: { "fill": Slab(()) },
    root: "fill",
    domain: Ui,
    shader: (
        nodes: {
            "uv": (op: "input.uv0"),
            "split": (op: "vector.split", inputs: { "v": Link("uv", "out") }),
            "prev": (op: "param.texture", inputs: { "texture": Value(Text("builtin:texture/white")) }),
            "s": (op: "texture.sample", inputs: { "texture": Link("prev", "out") }),
            "a": (op: "math.mul", inputs: { "a": Link("s", "r"), "b": Value(Float(0.5)) }),
            "b": (op: "math.mul", inputs: { "a": Link("split", "x"), "b": Value(Float(0.5)) }),
            "r": (op: "math.add", inputs: { "a": Link("a", "out"), "b": Link("b", "out") }),
            "rgba": (op: "vector.combine", inputs: { "x": Link("r", "out"), "y": Link("split", "y"), "w": Value(Float(1.0)) }),
        },
        drives: { "fill.base_color": Link("rgba", "xyzw") },
    ),
)"#;

/// A flat colour, no graph.
const SOLID_RON: &str = r#"(
    nodes: { "fill": Slab((base_color: (0.25, 0.5, 0.75, 1.0))) },
    root: "fill",
    domain: Ui,
)"#;

/// The test's imported materials, the built-ins besides.
struct Source(BTreeMap<String, Material>);

impl AssetSource for Source {
    fn mesh(&mut self, r: &AssetRef) -> Result<MeshData, String> {
        Builtin.mesh(r)
    }

    fn material(&mut self, r: &AssetRef) -> Result<Material, String> {
        match self.0.get(&r.to_string()) {
            Some(m) => Ok(m.clone()),
            None => Builtin.material(r),
        }
    }

    fn texture(&mut self, r: &AssetRef) -> Result<TextureData, String> {
        match Builtin::of(r) {
            Some(BuiltinAsset::Texture(t)) => Ok(t),
            _ => Err(format!("no {r}")),
        }
    }
}

fn source() -> Source {
    let ron = |t: &str| read_material(t).unwrap();
    let mut materials = BTreeMap::from([
        (GRADIENT.to_owned(), ron(GRADIENT_RON)),
        (FEEDBACK.to_owned(), ron(FEEDBACK_RON)),
        (SOLID.to_owned(), ron(SOLID_RON)),
        (PRINT.to_owned(), ron(PRINT_RON)),
        (ADVECT.to_owned(), canvas_material(ADVECT_GDSHADER)),
        (TINTED.to_owned(), canvas_material(TINTED_GDSHADER)),
        (VOLUME.to_owned(), canvas_material(VOLUME_GDSHADER)),
        (LOOPED.to_owned(), canvas_material(LOOPED_GDSHADER)),
        (SWAPPED.to_owned(), canvas_material(SWAPPED_GDSHADER)),
        (MURK.to_owned(), canvas_material(MURK_GDSHADER)),
    ]);
    let shown = M1 {
        base_color: [1.0; 4],
        unlit: true,
        ..M1::default()
    };
    materials.insert(SHOW.to_owned(), shown.into());
    Source(materials)
}

fn op(created: Option<TransientId>, op: AssetOp) -> QueuedAsset {
    QueuedAsset {
        actor: "script:t".into(),
        processor: String::new(),
        tick: 0,
        created,
        command: AssetCommand { op, record: false },
    }
}

/// Render target `n` of `size` texels a side (transparent black) and the command making it.
fn target(n: u32, size: u32) -> (TransientId, QueuedAsset) {
    target_in(n, size, PixelFormat::Rgba8Srgb)
}

/// [`target`] in `format`.
fn target_in(n: u32, size: u32, format: PixelFormat) -> (TransientId, QueuedAsset) {
    let id = TransientId::scripted(TransientKind::Texture, 9, n);
    let image = TextureImage {
        width: size,
        height: size,
        format,
        bytes: vec![0; (size * size) as usize * format.bytes_per_pixel()],
    };
    (id, op(Some(id), AssetOp::CreateTexture(image)))
}

/// A `FEEDBACK` instance sampling `prev`.
fn feedback(prev: TransientId, n: u32) -> (TransientId, QueuedAsset) {
    let id = TransientId::scripted(TransientKind::Material, 9, n);
    let params = vec![Param::texture("prev", prev.to_string())];
    let make = op(
        Some(id),
        AssetOp::CreateMaterial {
            parent: FEEDBACK.to_owned(),
            params,
        },
    );
    (id, make)
}

fn draw(target: TransientId, material: impl ToString) -> QueuedAsset {
    op(
        None,
        AssetOp::DrawMaterial {
            target,
            material: material.to_string(),
        },
    )
}

fn reference(id: TransientId) -> AssetRef {
    TransientRef::from(id).into()
}

/// A play world drawing on the GPU (`gpu`) or with the CPU painter.
fn play_world(gpu: bool) -> World {
    let mut world = World::new();
    world.insert_resource(TransientSession::default());
    match gpu {
        true => drop(world.insert_resource(GpuDraws::default())),
        false => drop(world.insert_resource(Painter(Arc::new(UiPainter)))),
    }
    world
}

fn run(world: &mut World, queue: Vec<QueuedAsset>) {
    world.insert_resource(AssetQueue(queue));
    let refused = apply_script_assets(world, &mut source());
    assert!(refused.is_empty(), "{refused:?}");
}

/// Exposure 1, linear tone mapping: an unlit surface shows its colour.
fn camera() -> Camera {
    Camera {
        projection: Projection::Perspective {
            fov_y: 1.0,
            near: 0.05,
            far: 100.0,
        },
        msaa: Msaa::Off,
        exposure_ev100: (1.0f32 / 1.2).log2(),
        tonemap: Tonemap::Linear,
        clear: [0.0, 0.0, 0.0, 1.0],
        ..Camera::reference()
    }
}

/// Hands `world`'s queued GPU draws to `r` and renders one frame of `scene` reading `world`'s
/// transient assets.
fn frame(r: &mut Renderer, scene: &mut Scene, world: &World) -> concordia_render::Image {
    let draws = world.resource::<GpuDraws>().unwrap().take();
    r.queue_material_draws(draws);
    let session = world.resource::<TransientSession>().unwrap();
    let mut rest = source();
    let mut assets = session.assets.over(&mut rest);
    let rw = concordia_render::RenderWorld::extract(&scene.world);
    let image = r
        .render(
            &rw,
            &mut assets,
            &concordia_render::RenderRequest {
                camera: None,
                view: None,
                width: 32,
                height: 32,
                overlays: None,
                view_mode: concordia_render::ViewMode::lit,
                debug: Vec::new(),
                rigs: Vec::new(),
                ui: Default::default(),
            },
        )
        .expect("render");
    assert_eq!(
        r.queued_material_draws(),
        0,
        "a frame runs every queued draw"
    );
    image
}

fn empty_scene() -> Scene {
    let mut s = Scene::new();
    s.camera(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO, camera());
    s
}

/// The CPU copy of `id`'s texels in `world`.
fn cpu_texels(world: &World, id: TransientId) -> Vec<u8> {
    let session = world.resource::<TransientSession>().unwrap();
    session.assets.texture_of(id).unwrap().mips[0].clone()
}

#[test]
fn a_2048_render_target_is_drawn_on_the_gpu() {
    let Some(mut r) = renderer() else { return };
    const SIZE: u32 = 2048;
    let mut world = play_world(true);
    let (a, make) = target(0, SIZE);
    run(&mut world, vec![make, draw(a, GRADIENT)]);
    assert!(
        cpu_texels(&world, a).iter().all(|b| *b == 0),
        "a GPU draw leaves the CPU copy alone"
    );
    let mut scene = empty_scene();
    frame(&mut r, &mut scene, &world);
    let texels = r
        .read_render_target(&reference(a))
        .unwrap()
        .expect("a target");
    assert_eq!((texels.width, texels.height), (SIZE, SIZE));
    let bytes = &texels.mips[0];
    for (x, y) in [(0, 0), (1023, 7), (2047, 2047), (517, 1900)] {
        let i = ((y * SIZE + x) * 4) as usize;
        let u = (x as f32 + 0.5) / SIZE as f32;
        let red = concordia_render_types::tonemap::srgb_decode(f32::from(bytes[i]) / 255.0);
        assert!((red - u).abs() < 0.01, "({x}, {y}): red {red}, u {u}");
        assert_eq!(bytes[i + 3], 255, "opaque");
    }
}

#[test]
fn ping_pong_on_the_gpu_matches_the_cpu_painter_over_frames() {
    let Some(mut r) = renderer() else { return };
    const SIZE: u32 = 64;
    const FRAMES: usize = 4;
    let setup = |world: &mut World| {
        let (a, make_a) = target(0, SIZE);
        let (b, make_b) = target(1, SIZE);
        let (from_a, make_from_a) = feedback(a, 2);
        let (from_b, make_from_b) = feedback(b, 3);
        run(
            world,
            vec![make_a, make_b, make_from_a, make_from_b, draw(a, GRADIENT)],
        );
        (a, b, from_a, from_b)
    };
    let mut cpu = play_world(false);
    let mut gpu = play_world(true);
    let (a, b, from_a, from_b) = setup(&mut cpu);
    assert_eq!(setup(&mut gpu), (a, b, from_a, from_b));
    let mut scene = empty_scene();
    for _ in 0..FRAMES {
        for world in [&mut cpu, &mut gpu] {
            run(world, vec![draw(b, from_a), draw(a, from_b)]);
        }
        frame(&mut r, &mut scene, &gpu);
    }
    for id in [a, b] {
        let want = cpu_texels(&cpu, id);
        assert!(
            want.chunks(4).any(|t| t[0] > 100) && want.chunks(4).any(|t| t[1] > 100),
            "the field has structure in red and green"
        );
        let got = r.read_render_target(&reference(id)).unwrap().unwrap();
        let worst = want
            .iter()
            .zip(&got.mips[0])
            .map(|(w, g)| w.abs_diff(*g))
            .max()
            .unwrap();
        assert!(worst <= 2, "{id}: worst channel difference {worst}/255");
    }
}

/// A half-float texture's channels as `f32`.
fn halves(bytes: &[u8]) -> Vec<f32> {
    bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|h| half::f16::from_le_bytes(*h).to_f32())
        .collect()
}

#[test]
fn rgba16f_ping_pong_on_the_gpu_matches_the_cpu_painter() {
    let Some(mut r) = renderer() else { return };
    const SIZE: u32 = 64;
    const FRAMES: usize = 4;
    let setup = |world: &mut World| {
        let (a, make_a) = target_in(0, SIZE, PixelFormat::Rgba16Float);
        let (b, make_b) = target_in(1, SIZE, PixelFormat::Rgba16Float);
        let (from_a, make_from_a) = feedback(a, 2);
        let (from_b, make_from_b) = feedback(b, 3);
        run(
            world,
            vec![make_a, make_b, make_from_a, make_from_b, draw(a, GRADIENT)],
        );
        (a, b, from_a, from_b)
    };
    let mut cpu = play_world(false);
    let mut gpu = play_world(true);
    let (a, b, from_a, from_b) = setup(&mut cpu);
    assert_eq!(setup(&mut gpu), (a, b, from_a, from_b));
    let mut scene = empty_scene();
    for _ in 0..FRAMES {
        for world in [&mut cpu, &mut gpu] {
            run(world, vec![draw(b, from_a), draw(a, from_b)]);
        }
        frame(&mut r, &mut scene, &gpu);
    }
    for id in [a, b] {
        let want = halves(&cpu_texels(&cpu, id));
        let between = want
            .iter()
            .filter(|v| ((**v * 255.0) - (**v * 255.0).round()).abs() > 0.1)
            .count();
        assert!(
            between > 100,
            "{id}: {between} channels between 8-bit steps"
        );
        let got = r.read_render_target(&reference(id)).unwrap().unwrap();
        assert_eq!(got.format, concordia_assets::TextureFormat::Rgba16Float);
        let got = halves(&got.mips[0]);
        assert_eq!(got.len(), want.len());
        let worst = want
            .iter()
            .zip(&got)
            .map(|(w, g)| (w - g).abs())
            .fold(0.0f32, f32::max);
        assert!(worst <= 2e-3, "{id}: worst channel difference {worst}");
    }
}

#[test]
fn a_gpu_drawn_render_target_is_bound_as_a_texture_parameter() {
    let Some(mut r) = renderer() else { return };
    let mut world = play_world(true);
    let (a, make) = target(0, 16);
    // An instance of the unlit `SHOW` whose base colour texture is the target.
    let shown = TransientId::scripted(TransientKind::Material, 9, 1);
    let params = vec![Param::texture("surface.base_color_texture", a.to_string())];
    let make_shown = op(
        Some(shown),
        AssetOp::CreateMaterial {
            parent: SHOW.to_owned(),
            params,
        },
    );
    run(&mut world, vec![make, make_shown, draw(a, SOLID)]);
    let mut scene = empty_scene();
    let material = reference(shown);
    scene.mesh(
        "cube",
        material,
        Vec3::ZERO,
        Quat::IDENTITY,
        Vec3::splat(4.0),
    );
    // The draw runs first in the frame, so the cube shows the target in the same frame.
    let image = frame(&mut r, &mut scene, &world);
    let want = [0.25f32, 0.5, 0.75]
        .map(|c| (concordia_render_types::tonemap::srgb_encode(c) * 255.0).round() as i32);
    let got = pixel(&image, 16, 16);
    for c in 0..3 {
        assert!(
            (i32::from(got[c]) - want[c]).abs() <= 3,
            "centre pixel {got:?}, the target's colour {want:?}"
        );
    }
}

#[test]
fn a_render_target_over_the_limit_is_refused() {
    let mut world = play_world(true);
    let id = TransientId::scripted(TransientKind::Texture, 9, 0);
    let image = TextureImage {
        width: concordia_assets::MAX_DRAW_SIZE + 1,
        height: 1,
        format: PixelFormat::Rgba8Srgb,
        bytes: vec![0; (concordia_assets::MAX_DRAW_SIZE as usize + 1) * 4],
    };
    world.insert_resource(AssetQueue(vec![
        op(Some(id), AssetOp::CreateTexture(image)),
        draw(id, GRADIENT),
    ]));
    let refused = apply_script_assets(&mut world, &mut source());
    assert_eq!(refused.len(), 1, "{refused:?}");
    assert!(
        refused[0].error.contains("1..=4096 texels a side"),
        "{}",
        refused[0].error
    );
    assert!(world.resource::<GpuDraws>().unwrap().take().is_empty());
}

/// An instance of imported material `parent` with `params`.
fn instance(n: u32, parent: &str, params: Vec<Param>) -> (TransientId, QueuedAsset) {
    let id = TransientId::scripted(TransientKind::Material, 9, n);
    let make = op(
        Some(id),
        AssetOp::CreateMaterial {
            parent: parent.to_owned(),
            params,
        },
    );
    (id, make)
}

/// Linear channel `c` of texel (x, y) of an sRGB target `size` texels wide.
fn linear(bytes: &[u8], size: u32, (x, y): (u32, u32), c: usize) -> f32 {
    let i = ((y * size + x) * 4) as usize + c;
    concordia_render_types::tonemap::srgb_decode(f32::from(bytes[i]) / 255.0)
}

#[test]
fn a_translated_canvas_item_shader_stamps_its_sources_on_the_gpu() {
    let Some(mut r) = renderer() else { return };
    const SIZE: u32 = 64;
    let mut world = play_world(true);
    let (a, make_a) = target(0, SIZE);
    let (b, make_b) = target(1, SIZE);
    let params = vec![
        Param::texture("previous", b.to_string()),
        Param::vector("sources_0", &[-1.0, -1.0, 0.5, 0.0]),
        Param::vector("sources_1", &[0.25, 0.25, 0.1, 0.0]),
        Param::scalar("source_count", 2.0),
    ];
    let (step, make_step) = instance(2, ADVECT, params);
    // Made one frame, drawn the next (a texture parameter binds once its texture is loaded).
    run(&mut world, vec![make_a, make_b, make_step]);
    let mut scene = empty_scene();
    frame(&mut r, &mut scene, &world);
    run(&mut world, vec![draw(a, step)]);
    frame(&mut r, &mut scene, &world);
    let got = r.read_render_target(&reference(a)).unwrap().unwrap();
    let bytes = &got.mips[0];
    // Source 0 lies off the target; source 1 stamps.
    assert!(
        linear(bytes, SIZE, (16, 16), 0) > 0.99,
        "stamped at source 1"
    );
    assert!(
        linear(bytes, SIZE, (48, 48), 0) < 0.01,
        "the empty field halves to 0"
    );
    let v = (40.0 + 0.5) / SIZE as f32;
    assert!(
        (linear(bytes, SIZE, (8, 40), 1) - v).abs() < 0.02,
        "green is v"
    );
}

#[test]
fn a_straight_line_canvas_item_matches_the_cpu_painter() {
    let Some(mut r) = renderer() else { return };
    const SIZE: u32 = 32;
    let mut cpu = play_world(false);
    let mut gpu = play_world(true);
    for world in [&mut cpu, &mut gpu] {
        let (a, make) = target(0, SIZE);
        run(world, vec![make, draw(a, TINTED)]);
    }
    let mut scene = empty_scene();
    frame(&mut r, &mut scene, &gpu);
    let a = TransientId::scripted(TransientKind::Texture, 9, 0);
    let want = cpu_texels(&cpu, a);
    let got = r.read_render_target(&reference(a)).unwrap().unwrap();
    let worst = want
        .iter()
        .zip(&got.mips[0])
        .map(|(w, g)| w.abs_diff(*g))
        .max()
        .unwrap();
    assert!(worst <= 2, "worst channel difference {worst}/255");
    assert!(
        (linear(&want, SIZE, (24, 8), 0) - 24.5 / 32.0).abs() < 0.02,
        "red is u"
    );
}

#[test]
fn a_sampler3d_reads_a_packed_volume_across_its_slices() {
    let Some(mut r) = renderer() else { return };
    use concordia_script_protocol::asset::array::TextureArray;
    const SIZE: u32 = 16;
    // Four 4×4 slices, red = slice / 3.
    let slices: Vec<TextureImage> = (0..4u8)
        .map(|k| TextureImage {
            width: 4,
            height: 4,
            format: PixelFormat::Rgba8Linear,
            bytes: [k * 85, 0, 0, 255].repeat(16),
        })
        .collect();
    let volume = TextureArray::pack_volume(&slices).unwrap();
    let mut world = play_world(true);
    let tex = TransientId::scripted(TransientKind::Texture, 9, 5);
    let make_tex = op(Some(tex), AssetOp::CreateTexture(volume.image.clone()));
    let mut targets = Vec::new();
    let mut queue = vec![make_tex];
    let mut draws = Vec::new();
    // Slice centres sit at (k + 0.5) / 4; halfway between slices 1 and 2 blends them.
    for (n, depth) in [(0u32, 0.125f32), (1, 0.375), (2, 0.5)] {
        let (t, make) = target(10 + n, SIZE);
        let mut params = volume.params("vol", &tex.to_string());
        params.push(Param::scalar("depth", depth));
        let (m, make_m) = instance(20 + n, VOLUME, params);
        queue.extend([make, make_m]);
        draws.push(draw(t, m));
        targets.push(t);
    }
    run(&mut world, queue);
    let mut scene = empty_scene();
    frame(&mut r, &mut scene, &world);
    run(&mut world, draws);
    frame(&mut r, &mut scene, &world);
    for (t, want) in targets.iter().zip([0.0f32, 85.0 / 255.0, 127.5 / 255.0]) {
        let got = r.read_render_target(&reference(*t)).unwrap().unwrap();
        let red = linear(&got.mips[0], SIZE, (8, 8), 0);
        eprintln!(
            "DBG vol {:?}",
            &got.mips[0][(8 * 16 + 8) * 4..(8 * 16 + 8) * 4 + 4]
        );
        assert!((red - want).abs() < 0.02, "{t}: red {red}, want {want}");
    }
}

/// A widget box `size` pixels a side at the origin filled by `material`, drawn on the GPU.
fn material_box(material: &str, size: f32) -> concordia_api::UiDrawList {
    use concordia_api::{UiMaterialFill, UiPaint, UiQuad, UiTexture, UiTextureFormat};
    let paint = UiPaint::Texture {
        texture: 0,
        uv: [0.0, 0.0, 1.0, 1.0],
        tint: [1.0; 4],
    };
    concordia_api::UiDrawList {
        quads: vec![UiQuad::new([0.0, 0.0, size, size], paint)],
        textures: vec![UiTexture {
            key: 1,
            generation: 0,
            width: size as u32,
            height: size as u32,
            format: UiTextureFormat::Rgba8Srgb,
            pixels: Vec::new().into(),
            material: Some(UiMaterialFill {
                material: material.to_owned(),
                tint: [1.0; 4],
                rect: [0.0, 0.0, size, size],
                viewport: [size, size],
                time: 0.0,
            }),
        }],
        post: Vec::new(),
        ..Default::default()
    }
}

#[test]
fn a_looping_canvas_shader_filling_a_widget_matches_its_render_target_draw() {
    let Some(mut r) = renderer() else { return };
    const SIZE: u32 = 64;
    let mut world = play_world(true);
    let (a, make) = target(0, SIZE);
    run(&mut world, vec![make, draw(a, LOOPED)]);
    r.queue_material_draws(world.resource::<GpuDraws>().unwrap().take());
    let scene = empty_scene();
    let session = world.resource::<TransientSession>().unwrap();
    let mut rest = source();
    let mut assets = session.assets.over(&mut rest);
    let request = concordia_render::RenderRequest {
        camera: None,
        view: None,
        width: SIZE,
        height: SIZE,
        overlays: None,
        view_mode: concordia_render::ViewMode::lit,
        debug: Vec::new(),
        rigs: Vec::new(),
        ui: material_box(LOOPED, SIZE as f32),
    };
    let rw = concordia_render::RenderWorld::extract(&scene.world);
    let image = r.render(&rw, &mut assets, &request).expect("render");
    let target = r
        .read_render_target(&reference(a))
        .unwrap()
        .expect("a target");
    let mut worst = 0;
    for y in 0..SIZE {
        for x in 0..SIZE {
            let i = ((y * SIZE + x) * 4) as usize;
            let (got, want) = (pixel(&image, x, y), &target.mips[0][i..i + 4]);
            for c in 0..3 {
                worst = worst.max(got[c].abs_diff(want[c]));
            }
        }
    }
    assert!(
        worst <= 1,
        "the widget box differs from the target by {worst}/255"
    );
    let right = pixel(&image, SIZE - 1, 0)[0];
    assert!(
        right > 240,
        "the loop ran on the GPU (red = u at the right edge: {right})"
    );
}

/// A 32² frame of a scene cleared to `clear` with `ui` over it.
fn cleared_frame(
    r: &mut Renderer,
    clear: [f32; 4],
    ui: concordia_api::UiDrawList,
) -> concordia_render::Image {
    let mut scene = Scene::new();
    scene.camera(
        Vec3::new(0.0, 0.0, 5.0),
        Vec3::ZERO,
        Camera { clear, ..camera() },
    );
    let rw = concordia_render::RenderWorld::extract(&scene.world);
    let request = concordia_render::RenderRequest {
        camera: None,
        view: None,
        width: 32,
        height: 32,
        overlays: None,
        view_mode: concordia_render::ViewMode::lit,
        debug: Vec::new(),
        rigs: Vec::new(),
        ui,
    };
    r.render(&rw, &mut source(), &request).expect("render")
}

#[test]
fn a_screen_reading_canvas_item_runs_as_a_post_process_over_the_scene() {
    let Some(mut r) = renderer() else { return };
    let clear = [0.6, 0.2, 0.05, 1.0];
    let plain = cleared_frame(&mut r, clear, concordia_api::UiDrawList::default());
    let mut ui = material_box(SWAPPED, 32.0);
    let fill = ui.textures.remove(0).material.unwrap();
    ui.quads.clear();
    ui.post.push(fill);
    let swapped = cleared_frame(&mut r, clear, ui);
    for (x, y) in [(0, 0), (16, 9), (31, 31)] {
        let (p, s) = (pixel(&plain, x, y), pixel(&swapped, x, y));
        assert!(p[0] > p[1] + 40, "the scene is red over green: {p:?}");
        for (got, want) in [(s[0], p[1]), (s[1], p[0]), (s[2], p[2])] {
            assert!(
                got.abs_diff(want) <= 2,
                "at ({x}, {y}): {s:?} is not {p:?} swapped"
            );
        }
    }
}

/// The sRGB encoding of linear `c` in 0..1.
fn encode(c: f32) -> f32 {
    match c <= 0.003_130_8 {
        true => c * 12.92,
        false => 1.055 * c.powf(1.0 / 2.4) - 0.055,
    }
}

#[test]
fn a_screen_reading_canvas_item_works_on_the_tonemapped_display_frame() {
    let Some(mut r) = renderer() else { return };
    // Red above 1: the tone mapper (Linear: clamped) caps it before Godot's 2D shader sees it.
    let clear = [1.6, 0.3, 0.05, 1.0];
    let mut ui = material_box(MURK, 32.0);
    let fill = ui.textures.remove(0).material.unwrap();
    ui.quads.clear();
    ui.post.push(fill);
    let image = cleared_frame(&mut r, clear, ui);
    // Godot (`use_hdr_2d` off): the canvas reads and writes the tonemapped sRGB-encoded frame.
    let s = [0, 1, 2].map(|c| encode(clear[c].clamp(0.0, 1.0)));
    let grey = 0.299 * s[0] + 0.587 * s[1] + 0.114 * s[2];
    let want = s.map(|c| ((c + grey) * 0.25 * 255.0).round() as u8);
    let mut worst = 0;
    for (x, y) in [(0, 0), (16, 9), (31, 31)] {
        let got = pixel(&image, x, y);
        eprintln!("gap: at ({x}, {y}) {got:?}, Godot {want:?}");
        for c in 0..3 {
            worst = worst.max(got[c].abs_diff(want[c]));
        }
    }
    assert!(
        worst <= 2,
        "the overlay differs from Godot's by {worst}/255"
    );
    // In a box (a canvas item's rect), only the box is murked; the scene shows around it.
    let mut ui = material_box(MURK, 32.0);
    let mut fill = ui.textures.remove(0).material.unwrap();
    fill.rect = [8.0, 8.0, 16.0, 16.0];
    ui.quads.clear();
    ui.post.push(fill);
    let boxed = cleared_frame(&mut r, clear, ui);
    let plain = s.map(|c| (c * 255.0).round() as u8);
    for ((x, y), want) in [
        ((12, 12), want),
        ((20, 23), want),
        ((2, 2), plain),
        ((28, 9), plain),
    ] {
        let got = pixel(&boxed, x, y);
        for c in 0..3 {
            assert!(
                got[c].abs_diff(want[c]) <= 2,
                "at ({x}, {y}): {got:?}, want {want:?}"
            );
        }
    }
}

/// Stamps into a kept render target on the GPU (M21 21.111) match the CPU painter's over frames:
/// three overlapping brushes, one past the target's corner (clipped), blend over the texels
/// before them, and the texels outside every stamp stay transparent black.
#[test]
fn stamps_on_the_gpu_accumulate_as_the_cpu_painter_does() {
    let Some(mut r) = renderer() else { return };
    const SIZE: u32 = 16;
    let stamp = |target, x, y| {
        let at = StampRect {
            x,
            y,
            width: 6,
            height: 5,
        };
        op(
            None,
            AssetOp::StampMaterial {
                target,
                material: PRINT.to_owned(),
                at,
            },
        )
    };
    let mut cpu = play_world(false);
    let mut gpu = play_world(true);
    let (a, make) = target(0, SIZE);
    run(&mut cpu, vec![make.clone()]);
    run(&mut gpu, vec![make]);
    let mut scene = empty_scene();
    for (x, y) in [(3, 4), (6, 6), (13, -2)] {
        for world in [&mut cpu, &mut gpu] {
            run(world, vec![stamp(a, x, y)]);
        }
        frame(&mut r, &mut scene, &gpu);
    }
    let want = cpu_texels(&cpu, a);
    assert!(want.chunks(4).any(|t| t[3] > 100), "the stamps left alpha");
    assert!(
        want[..4].iter().all(|b| *b == 0),
        "texel (0, 0) is untouched"
    );
    let got = r.read_render_target(&reference(a)).unwrap().unwrap();
    let worst = want
        .iter()
        .zip(&got.mips[0])
        .map(|(w, g)| w.abs_diff(*g))
        .max()
        .unwrap();
    assert!(worst <= 2, "worst channel difference {worst}/255");
}
