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
use concordia_script_protocol::asset::{AssetCommand, AssetOp, Param, PixelFormat, TextureImage};
use concordia_script_protocol::{AssetQueue, QueuedAsset};
use concordia_terra::World;
use concordia_ui::UiPainter;

const GRADIENT: &str = "asset:0193c1d4-0000-7000-8000-0000000057a0";
const FEEDBACK: &str = "asset:0193c1d4-0000-7000-8000-0000000057a1";
const SOLID: &str = "asset:0193c1d4-0000-7000-8000-0000000057a2";
const SHOW: &str = "asset:0193c1d4-0000-7000-8000-0000000057a3";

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
        tick: 0,
        created,
        command: AssetCommand { op, record: false },
    }
}

/// Render target `n` of `size` texels a side (transparent black) and the command making it.
fn target(n: u32, size: u32) -> (TransientId, QueuedAsset) {
    let id = TransientId::scripted(TransientKind::Texture, 9, n);
    let image = TextureImage {
        width: size,
        height: size,
        format: PixelFormat::Rgba8Srgb,
        bytes: vec![0; (size * size * 4) as usize],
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
