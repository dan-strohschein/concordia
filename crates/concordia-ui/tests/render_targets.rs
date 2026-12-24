//! Render targets a material draws into (M21 21.49; Unreal's `UTextureRenderTarget2D` and
//! `DrawMaterialToRenderTarget`). A script's `DrawMaterial` command runs a Ui-domain material over
//! every texel of a transient texture through the UI module's painter (the bake's CPU
//! evaluation), so the texels are the same on every backend.
//!
//! - **Gradient** over an 8 × 2 target: texel x's centre is u = (x + 0.5) / 8, so its red is u
//!   (linear) and the texture holds it sRGB-encoded, opaque.
//! - **Ping-pong:** `half` samples its `prev` texture and halves the red. Drawing B from A, then A
//!   from B, leaves A at u / 4 and B at u / 2 (8-bit sRGB between draws: within 0.01).

use std::collections::BTreeMap;
use std::sync::Arc;

use concordia_assets::transient::apply_script_assets;
use concordia_assets::{
    AssetRef, AssetSource, Builtin, BuiltinAsset, Material, MeshData, Painter, TextureData,
    TextureFormat, TransientSession, read_material,
};
use concordia_core::transient::{TransientId, TransientKind};
use concordia_render_types::tonemap::srgb_decode;
use concordia_script_protocol::asset::{
    AssetCommand, AssetOp, Param, PixelFormat, StampRect, TextureImage,
};
use concordia_script_protocol::{AssetQueue, QueuedAsset};
use concordia_terra::World;
use concordia_ui::UiPainter;

const GRADIENT: &str = "asset:0193c1d4-0000-7000-8000-0000000049a0";
const HALF: &str = "asset:0193c1d4-0000-7000-8000-0000000049a1";
const PRINT: &str = "asset:0193c1d4-0000-7000-8000-0000000049a2";

/// A footprint brush (M21 21.111): red 1 at half alpha.
fn print() -> Material {
    read_material(
        r#"(
    nodes: { "fill": Slab(()) },
    root: "fill",
    domain: Ui,
    shader: (
        nodes: {
            "rgba": (op: "vector.combine", inputs: { "x": Value(Float(1.0)), "w": Value(Float(0.5)) }),
        },
        drives: { "fill.base_color": Link("rgba", "xyzw") },
    ),
)"#,
    )
    .unwrap()
}

/// Red = u, opaque.
fn gradient() -> Material {
    read_material(
        r#"(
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
)"#,
    )
    .unwrap()
}

/// Red = half of `prev`'s red at the same UV, opaque.
fn half() -> Material {
    read_material(
        r#"(
    nodes: { "fill": Slab(()) },
    root: "fill",
    domain: Ui,
    shader: (
        nodes: {
            "prev": (op: "param.texture", inputs: { "texture": Value(Text("builtin:texture/white")) }),
            "s": (op: "texture.sample", inputs: { "texture": Link("prev", "out") }),
            "r": (op: "math.mul", inputs: { "a": Link("s", "r"), "b": Value(Float(0.5)) }),
            "rgba": (op: "vector.combine", inputs: { "x": Link("r", "out"), "w": Value(Float(1.0)) }),
        },
        drives: { "fill.base_color": Link("rgba", "xyzw") },
    ),
)"#,
    )
    .unwrap()
}

/// The two materials as imported assets, the built-ins besides.
struct Source(BTreeMap<String, Material>);

impl AssetSource for Source {
    fn mesh(&mut self, r: &AssetRef) -> Result<MeshData, String> {
        Builtin.mesh(r)
    }

    fn material(&mut self, r: &AssetRef) -> Result<Material, String> {
        self.0
            .get(&r.to_string())
            .cloned()
            .ok_or_else(|| format!("no {r}"))
    }

    fn texture(&mut self, r: &AssetRef) -> Result<TextureData, String> {
        match Builtin::of(r) {
            Some(BuiltinAsset::Texture(t)) => Ok(t),
            _ => Err(format!("no {r}")),
        }
    }
}

fn source() -> Source {
    Source(BTreeMap::from([
        (GRADIENT.to_owned(), gradient()),
        (HALF.to_owned(), half()),
        (PRINT.to_owned(), print()),
    ]))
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

fn target(n: u32) -> (TransientId, QueuedAsset) {
    let id = TransientId::scripted(TransientKind::Texture, 9, n);
    let image = TextureImage {
        width: 8,
        height: 2,
        format: PixelFormat::Rgba8Srgb,
        bytes: vec![0; 8 * 2 * 4],
    };
    (id, op(Some(id), AssetOp::CreateTexture(image)))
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

fn run(world: &mut World, queue: Vec<QueuedAsset>) {
    world.insert_resource(AssetQueue(queue));
    let refused = apply_script_assets(world, &mut source());
    assert!(refused.is_empty(), "{refused:?}");
}

/// Each texel's linear red in row 0.
fn reds(world: &World, id: TransientId) -> Vec<f32> {
    let t = world
        .resource::<TransientSession>()
        .unwrap()
        .assets
        .texture_of(id)
        .unwrap();
    assert_eq!(
        (t.width, t.height, t.format),
        (8, 2, TextureFormat::Rgba8Srgb)
    );
    (0..8)
        .map(|x| {
            let px = &t.mips[0][x * 4..x * 4 + 4];
            assert_eq!(px[3], 255, "opaque");
            srgb_decode(px[0] as f32 / 255.0)
        })
        .collect()
}

fn play_world() -> World {
    let mut world = World::new();
    world.insert_resource(TransientSession::default());
    world.insert_resource(Painter(Arc::new(UiPainter)));
    world
}

#[test]
fn a_material_draws_over_every_texel_of_a_render_target() {
    let mut world = play_world();
    let (a, make) = target(0);
    run(&mut world, vec![make, draw(a, GRADIENT)]);
    for (x, red) in reds(&world, a).into_iter().enumerate() {
        let u = (x as f32 + 0.5) / 8.0;
        assert!((red - u).abs() < 0.01, "texel {x}: {red} != {u}");
    }
}

#[test]
fn two_render_targets_ping_pong_through_a_sampling_material() {
    let mut world = play_world();
    let (a, make_a) = target(0);
    let (b, make_b) = target(1);
    let from = |prev: TransientId, n: u32| {
        let id = TransientId::scripted(TransientKind::Material, 9, n);
        let params = vec![Param::texture("prev", prev.to_string())];
        let make = op(
            Some(id),
            AssetOp::CreateMaterial {
                parent: HALF.to_owned(),
                params,
            },
        );
        (id, make)
    };
    let (from_a, make_from_a) = from(a, 2);
    let (from_b, make_from_b) = from(b, 3);
    run(
        &mut world,
        vec![make_a, make_b, make_from_a, make_from_b, draw(a, GRADIENT)],
    );
    run(&mut world, vec![draw(b, from_a)]);
    run(&mut world, vec![draw(a, from_b)]);
    for x in 0..8 {
        let u = (x as f32 + 0.5) / 8.0;
        let (ra, rb) = (reds(&world, a)[x], reds(&world, b)[x]);
        assert!((rb - u / 2.0).abs() < 0.01, "B texel {x}: {rb}");
        assert!((ra - u / 4.0).abs() < 0.01, "A texel {x}: {ra}");
    }
}

#[test]
fn draws_without_a_painter_or_into_a_non_texture_are_refused() {
    let mut world = World::new();
    world.insert_resource(TransientSession::default());
    let (a, make) = target(0);
    world.insert_resource(AssetQueue(vec![make, draw(a, GRADIENT)]));
    let refused = apply_script_assets(&mut world, &mut source());
    assert_eq!(refused.len(), 1);
    assert!(refused[0].error.contains("[ui]"), "{}", refused[0].error);
    let bad = AssetOp::DrawMaterial {
        target: TransientId::scripted(TransientKind::Mesh, 9, 0),
        material: GRADIENT.to_owned(),
    };
    assert!(bad.check().is_err(), "a mesh is no render target");
}

fn stamp(target: TransientId, x: i32, y: i32) -> QueuedAsset {
    let at = StampRect {
        x,
        y,
        width: 2,
        height: 2,
    };
    op(
        None,
        AssetOp::StampMaterial {
            target,
            material: PRINT.to_owned(),
            at,
        },
    )
}

/// Each texel's (linear red, alpha) in row 0.
fn reds_and_alphas(world: &World, id: TransientId) -> Vec<(f32, f32)> {
    let t = world
        .resource::<TransientSession>()
        .unwrap()
        .assets
        .texture_of(id)
        .unwrap();
    (0..8)
        .map(|x| {
            let px = &t.mips[0][x * 4..x * 4 + 4];
            (srgb_decode(px[0] as f32 / 255.0), px[3] as f32 / 255.0)
        })
        .collect()
}

/// Stamps into a kept render target (M21 21.111; Unreal's canvas `DrawMaterial` into a
/// `UTextureRenderTarget2D`): a half-alpha red brush stamped at x 1 one frame and x 2 the next
/// blends over what is there (alpha over), so the overlap holds 0.75 red and alpha, each lone
/// print 0.5, untouched texels 0; a stamp past the left edge is clipped to texel 0.
#[test]
fn stamps_into_a_render_target_accumulate_across_frames() {
    let mut world = play_world();
    let (a, make) = target(0);
    run(&mut world, vec![make, stamp(a, 1, 0)]);
    run(&mut world, vec![stamp(a, 2, 0)]);
    run(&mut world, vec![stamp(a, -1, 0)]);
    let expected = [0.5, 0.5, 0.75, 0.5, 0.0, 0.0, 0.0, 0.0];
    let texels = reds_and_alphas(&world, a);
    for (x, ((red, alpha), want)) in texels.into_iter().zip(expected).enumerate() {
        assert!((red - want).abs() < 0.01, "texel {x} red {red} != {want}");
        assert!(
            (alpha - want).abs() < 0.01,
            "texel {x} alpha {alpha} != {want}"
        );
    }
}
