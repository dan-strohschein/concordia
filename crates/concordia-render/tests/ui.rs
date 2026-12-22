//! The UI pass (ADR-0060): draw-list encoding (no GPU), the push constants' layout against
//! `ui.slang`, and goldens per feature (macOS GPU; skipped elsewhere unless required).
//!
//! Each quad is 48 floats: rect 0–3, clip 4–7, radii 8–11, border color 12–15, color/tint
//! 16–19, uv 20–23, gradient 24–27 (from, to | center, radius), mask 28–31 (center, start, cw),
//! 32 ccw, 33 border width, 34 opacity, 35 paint kind (0 none, 1 solid, 2 linear, 3 radial,
//! 4 texture, 5 glyph), 36 bindless texture, 37 first stop, 38 stop count, 39 flags (1 the
//! angular mask, 2 a border blended into the fill), 40–45 the render transform's columns (M21
//! 21.49; identity by default), 46–47 unused. Each stop is 8 floats: offset, three unused, then linear RGBA.
//! A triangle (kind 6, M21 21.31) packs corners 8–13, colors 14–25 and uvs 26–31 (36 its
//! texture, 37 set when textured); its six vertices are the three corners and a degenerate
//! repeat, and `ui_triangles_draw_their_vertex_colors_clipped` checks its pixels on the GPU.

mod common;

use concordia_api::{UiDrawList, UiMask, UiPaint, UiQuad, UiStop, UiTexture, UiTextureFormat};
use concordia_render::{UI_QUAD_FLOATS, UI_STOP_FLOATS, UiPush, encode_ui, shader_dir};
use concordia_shaders::{CompileRequest, ShaderCompiler, Stage, Target, check_layout};

fn texture(format: UiTextureFormat) -> UiTexture {
    UiTexture {
        key: 1,
        generation: 0,
        width: 2,
        height: 2,
        format,
        pixels: vec![255; 16].into(),
        material: None,
    }
}

#[test]
fn ui_quads_encode_to_forty_eight_floats_and_stops_to_eight() {
    let mut solid = UiQuad::new([1.0, 2.0, 3.0, 4.0], UiPaint::Solid([0.1, 0.2, 0.3, 0.4]));
    solid.clip = [5.0, 6.0, 7.0, 8.0];
    solid.radius = [1.0, 2.0, 3.0, 4.0];
    solid.border = 2.0;
    solid.border_color = [0.5, 0.6, 0.7, 0.8];
    solid.opacity = 0.75;
    solid.transform = [2.0, 0.0, 0.0, 2.0, -5.0, -6.0];
    let stops = vec![
        UiStop {
            offset: 0.0,
            color: [1.0, 0.0, 0.0, 1.0],
        },
        UiStop {
            offset: 1.0,
            color: [0.0, 0.0, 1.0, 1.0],
        },
    ];
    let linear = UiQuad::new(
        [0.0; 4],
        UiPaint::Linear {
            from: [1.0, 2.0],
            to: [3.0, 4.0],
            stops: stops.clone(),
        },
    );
    let radial = UiQuad::new(
        [0.0; 4],
        UiPaint::Radial {
            center: [5.0, 6.0],
            radius: [7.0, 8.0],
            stops,
        },
    );
    let mut tex = UiQuad::new(
        [0.0; 4],
        UiPaint::Texture {
            texture: 1,
            uv: [0.1, 0.2, 0.3, 0.4],
            tint: [1.0; 4],
        },
    );
    tex.mask = UiMask::Angular {
        center: [9.0, 10.0],
        start: 0.5,
        cw: 1.0,
        ccw: 2.0,
    };
    tex.border_blend = true;
    let glyph = UiQuad::new(
        [0.0; 4],
        UiPaint::Glyph {
            texture: 0,
            uv: [0.0, 0.0, 0.5, 0.5],
            color: [0.9; 4],
        },
    );
    let list = UiDrawList {
        quads: vec![solid, linear, radial, tex, glyph],
        textures: vec![
            texture(UiTextureFormat::R8),
            texture(UiTextureFormat::Rgba8Srgb),
        ],
        post: Vec::new(),
        ..Default::default()
    };
    let (quads, stops) = encode_ui(&list, &[17, 42]);
    assert_eq!(quads.len(), 5 * UI_QUAD_FLOATS);
    assert_eq!(stops.len(), 4 * UI_STOP_FLOATS);
    let q = |i: usize| &quads[i * UI_QUAD_FLOATS..(i + 1) * UI_QUAD_FLOATS];
    assert_eq!(
        &q(0)[0..20],
        &[
            1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 1.0, 2.0, 3.0, 4.0, 0.5, 0.6, 0.7, 0.8, 0.1,
            0.2, 0.3, 0.4
        ]
    );
    assert_eq!(&q(0)[33..40], &[2.0, 0.75, 1.0, 0.0, 0.0, 0.0, 0.0]);
    assert_eq!(&q(0)[40..46], &[2.0, 0.0, 0.0, 2.0, -5.0, -6.0]);
    assert_eq!(
        &q(1)[40..46],
        &concordia_api::UI_IDENTITY,
        "identity by default"
    );
    assert_eq!(&q(1)[24..28], &[1.0, 2.0, 3.0, 4.0]);
    assert_eq!(&q(1)[35..39], &[2.0, 0.0, 0.0, 2.0]);
    assert_eq!(&q(2)[24..28], &[5.0, 6.0, 7.0, 8.0]);
    assert_eq!(&q(2)[35..39], &[3.0, 0.0, 2.0, 2.0]);
    assert_eq!(&q(3)[16..24], &[1.0, 1.0, 1.0, 1.0, 0.1, 0.2, 0.3, 0.4]);
    assert_eq!(&q(3)[28..33], &[9.0, 10.0, 0.5, 1.0, 2.0]);
    assert_eq!(
        (q(3)[35], q(3)[36], q(3)[39]),
        (4.0, 42.0, 3.0),
        "mask and blend flags"
    );
    assert_eq!(&q(4)[16..20], &[0.9; 4]);
    assert_eq!((q(4)[35], q(4)[36]), (5.0, 17.0));
    assert_eq!(&stops[0..8], &[0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0]);
    assert_eq!(&stops[8..16], &[1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0]);
}

#[test]
fn ui_push_matches_ui_slang() {
    let compiler = concordia_testkit::shaders::shader_compiler();
    for target in [Target::Msl, Target::SpirV] {
        let module = compiler
            .compile(&CompileRequest {
                path: shader_dir().join("ui.slang"),
                entry: "ui_vs".into(),
                stage: Stage::Vertex,
                target,
                defines: Default::default(),
                include_dirs: vec![concordia_shaders::builtin_dir()],
            })
            .unwrap();
        check_layout::<UiPush>(&module.reflection.push.expect("push constants")).unwrap();
    }
}

#[test]
fn ui_triangles_encode_corners_colors_and_uvs() {
    let mut tri = UiQuad::new(
        [1.0, 2.0, 30.0, 40.0],
        UiPaint::Triangle {
            points: [[1.0, 2.0], [31.0, 2.0], [1.0, 42.0]],
            colors: [
                [1.0, 0.0, 0.0, 1.0],
                [0.0, 1.0, 0.0, 1.0],
                [0.0, 0.0, 1.0, 0.5],
            ],
            uvs: [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]],
            texture: Some(1),
        },
    );
    tri.clip = [0.0, 0.0, 16.0, 16.0];
    tri.opacity = 0.5;
    tri.radius = [9.0; 4];
    tri.border = 3.0;
    let plain = UiQuad::new([0.0; 4], UiPaint::triangle([[0.0; 2]; 3], [[1.0; 4]; 3]));
    let list = UiDrawList {
        quads: vec![tri, plain],
        textures: vec![
            texture(UiTextureFormat::R8),
            texture(UiTextureFormat::Rgba8Srgb),
        ],
        post: Vec::new(),
        ..Default::default()
    };
    let (quads, stops) = encode_ui(&list, &[17, 42]);
    assert!(stops.is_empty());
    let q = &quads[..UI_QUAD_FLOATS];
    assert_eq!(&q[0..8], &[1.0, 2.0, 30.0, 40.0, 0.0, 0.0, 16.0, 16.0]);
    assert_eq!(&q[8..14], &[1.0, 2.0, 31.0, 2.0, 1.0, 42.0], "corners");
    assert_eq!(
        &q[14..26],
        &[1.0, 0.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.5],
        "colors"
    );
    assert_eq!(&q[26..32], &[0.0, 0.0, 1.0, 0.0, 0.0, 1.0], "uvs");
    assert_eq!(
        &q[33..40],
        &[0.0, 0.5, 6.0, 42.0, 1.0, 0.0, 0.0],
        "no border, kind, texture"
    );
    let p = &quads[UI_QUAD_FLOATS..];
    assert_eq!((p[35], p[37]), (6.0, 0.0), "untextured");
}

/// Draws `list` over a black, untonemapped 64 × 64 frame.
fn draw(list: UiDrawList) -> Option<concordia_render::Image> {
    let mut renderer = common::renderer()?;
    let mut scene = common::Scene::new();
    let camera = concordia_render::Camera {
        clear: [0.0, 0.0, 0.0, 1.0],
        tonemap: concordia_render::Tonemap::Linear,
        ..Default::default()
    };
    scene.camera(
        concordia_core::math::Vec3::Z,
        concordia_core::math::Vec3::ZERO,
        camera,
    );
    let world = concordia_render::RenderWorld::extract(&scene.world);
    let request = concordia_render::RenderRequest {
        camera: None,
        view: None,
        width: 64,
        height: 64,
        overlays: None,
        view_mode: concordia_render::ViewMode::lit,
        debug: Vec::new(),
        rigs: Vec::new(),
        ui: list,
    };
    Some(
        renderer
            .render(&world, &mut scene.assets, &request)
            .expect("render"),
    )
}

/// Within 3 of 255 or 0 per channel, by `want` (1 high, 0 low).
fn assert_rgb(image: &concordia_render::Image, x: u32, y: u32, want: [u8; 3]) {
    let got = common::pixel(image, x, y);
    for k in 0..3 {
        let ok = match want[k] {
            1 => got[k] >= 252,
            _ => got[k] <= 3,
        };
        assert!(
            ok,
            "pixel ({x}, {y}) is {got:?}, wanted {want:?} (1 full, 0 none)"
        );
    }
}

/// GPU acceptance (Vulkan here, Metal on the author's Mac): a solid triangle covers its half of
/// its square and leaves the other; a vertex-colored triangle is red, green and blue at its
/// corners; a textured one samples its texture; the clip cuts a triangle at x = 16.
#[test]
fn ui_triangles_draw_their_vertex_colors_clipped() {
    const R: [f32; 4] = [1.0, 0.0, 0.0, 1.0];
    const G: [f32; 4] = [0.0, 1.0, 0.0, 1.0];
    const B: [f32; 4] = [0.0, 0.0, 1.0, 1.0];
    let tri = |points: [[f32; 2]; 3], colors| {
        let mut x = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
        for p in points {
            x = [
                x[0].min(p[0]),
                x[1].min(p[1]),
                x[2].max(p[0]),
                x[3].max(p[1]),
            ];
        }
        UiQuad::new(
            [x[0], x[1], x[2] - x[0], x[3] - x[1]],
            UiPaint::triangle(points, colors),
        )
    };
    let solid = tri([[0.0, 0.0], [32.0, 0.0], [0.0, 32.0]], [R; 3]);
    let shaded = tri([[32.0, 32.0], [64.0, 32.0], [32.0, 64.0]], [R, G, B]);
    let mut clipped = tri([[0.0, 32.0], [32.0, 32.0], [0.0, 64.0]], [B; 3]);
    clipped.clip = [0.0, 32.0, 16.0, 64.0];
    let mut textured = tri([[32.0, 0.0], [64.0, 0.0], [64.0, 32.0]], [[1.0; 4]; 3]);
    textured.paint = UiPaint::Triangle {
        points: [[32.0, 0.0], [64.0, 0.0], [64.0, 32.0]],
        colors: [[1.0; 4]; 3],
        uvs: [[0.25, 0.25]; 3],
        texture: Some(0),
    };
    let green = UiTexture {
        key: 7,
        generation: 0,
        width: 2,
        height: 2,
        format: UiTextureFormat::Rgba8Linear,
        pixels: [0u8, 255, 0, 255].repeat(4).into(),
        material: None,
    };
    let list = UiDrawList {
        quads: vec![solid, shaded, clipped, textured],
        textures: vec![green],
        post: Vec::new(),
        ..Default::default()
    };
    let Some(image) = draw(list) else {
        return;
    };
    assert_rgb(&image, 4, 4, [1, 0, 0]);
    assert_rgb(&image, 28, 28, [0, 0, 0]);
    // Pixel centres sit 1.5 px from the corners: 1.5 / 32 of each other color, about 61 in sRGB.
    let near_red = common::pixel(&image, 33, 33);
    assert!(
        near_red[0] > 240 && near_red[1] < 70 && near_red[2] < 70,
        "{near_red:?}"
    );
    let near_green = common::pixel(&image, 61, 33);
    assert!(near_green[1] > 200 && near_green[0] < 100, "{near_green:?}");
    let near_blue = common::pixel(&image, 33, 61);
    assert!(near_blue[2] > 200 && near_blue[0] < 100, "{near_blue:?}");
    assert_rgb(&image, 4, 36, [0, 0, 1]);
    assert_rgb(&image, 20, 34, [0, 0, 0]);
    assert_rgb(&image, 60, 4, [0, 1, 0]);
    assert_rgb(&image, 36, 28, [0, 0, 0]);
}

/// A 64 × 64 UI world: a white "I" at 40 px with a 3 px red outline at (4, 4), and a 24 × 24
/// box at (36, 36) filled by a UI material whose colour is (u, v, 1).
fn effects_ui() -> UiDrawList {
    use concordia_core::id::DeterministicIdGen;
    use concordia_scene::builtin::Parent;
    use concordia_ui::*;
    let mut world = concordia_terra::World::new();
    let mut ids = DeterministicIdGen::new(5);
    let pinned = |l: f32, t: f32, r: f32, b: f32| UiNode {
        position: Position::Anchored(Anchored {
            offsets: Edges::new(l, t, r, b),
            ..Anchored::default()
        }),
        ..UiNode::default()
    };
    let root = world.spawn(&mut ids).unwrap();
    world
        .insert(
            root,
            UiRoot {
                canvas: [64.0, 64.0],
                ..UiRoot::default()
            },
        )
        .unwrap();
    world.insert(root, UiNode::default()).unwrap();
    let label = world.spawn(&mut ids).unwrap();
    world.insert(label, pinned(4.0, 4.0, 34.0, 60.0)).unwrap();
    world.insert(label, Parent(root)).unwrap();
    world.insert(label, UiText::plain("I")).unwrap();
    let style = UiStyle {
        font_size: Some(40.0),
        color: Some([1.0; 4]),
        text_outline: Some(TextOutline {
            width: 3.0,
            color: [1.0, 0.0, 0.0, 1.0],
        }),
        ..UiStyle::default()
    };
    world.insert(label, style).unwrap();
    let reference: concordia_assets::AssetRef = "asset:0193c1d4-0000-7000-8000-0000000021a1"
        .parse()
        .unwrap();
    let material = concordia_assets::read_material(
        r#"(
    nodes: { "fill": Slab(()) },
    root: "fill",
    domain: Ui,
    shader: (
        nodes: {
            "uv": (op: "input.uv0"),
            "split": (op: "vector.split", inputs: { "v": Link("uv", "out") }),
            "rgba": (op: "vector.combine", inputs: { "x": Link("split", "x"), "y": Link("split", "y"), "z": Value(Float(1.0)), "w": Value(Float(1.0)) }),
        },
        drives: { "fill.base_color": Link("rgba", "xyzw") },
    ),
)"#,
    )
    .unwrap();
    let mut assets = MemoryAssets::default();
    assets.insert_material(&reference, material);
    let panel = world.spawn(&mut ids).unwrap();
    world.insert(panel, pinned(36.0, 36.0, 60.0, 60.0)).unwrap();
    world.insert(panel, Parent(root)).unwrap();
    let fill = UiStyle {
        background: Some(Background::Material {
            material: reference,
            texture: None,
            tint: [1.0; 4],
        }),
        ..UiStyle::default()
    };
    world.insert(panel, fill).unwrap();
    UiContext::default().draw(&world, &mut assets, &concordia_api::UiFrame::new(64, 64))
}

/// GPU acceptance (M21 21.40): an outlined label shows its red outline around the white fill,
/// and a material box shows its bake: blue everywhere, red rising to the right and green
/// downward (as the CPU's `ui_color` gives it).
#[test]
fn ui_outlines_and_material_boxes_draw() {
    let list = effects_ui();
    let Some(image) = draw(list) else {
        return;
    };
    let row: Vec<[u8; 4]> = (0..34).map(|x| common::pixel(&image, x, 30)).collect();
    let red = row
        .iter()
        .filter(|p| p[0] > 200 && p[1] < 80 && p[2] < 80)
        .count();
    let white = row
        .iter()
        .filter(|p| p[0] > 200 && p[1] > 200 && p[2] > 200)
        .count();
    assert!(white >= 2, "the stem's fill: {row:?}");
    assert!(red >= 4, "an outline each side of the stem: {row:?}");
    let first_ink = row.iter().position(|p| p[0] > 100).unwrap();
    assert!(
        row[first_ink][1] < 80,
        "the outline comes before the fill from the left: {row:?}"
    );

    let tl = common::pixel(&image, 37, 37);
    let br = common::pixel(&image, 58, 58);
    assert!(tl[2] > 240 && br[2] > 240, "blue throughout: {tl:?} {br:?}");
    assert!(
        tl[0] < 90 && tl[1] < 90,
        "dark red and green top left: {tl:?}"
    );
    assert!(
        br[0] > 240 && br[1] > 240,
        "full red and green bottom right: {br:?}"
    );
    let mid = common::pixel(&image, 48, 37);
    assert!(
        mid[0] > tl[0] + 60 && mid[1] < 90,
        "red rises to the right: {mid:?}"
    );
}

/// GPU acceptance (M21 21.49): a red 16 × 16 box at (8, 8) scaled 2 about its centre (16, 16)
/// covers 0..32 (transform columns [2, 0, 0, 2, −16, −16]); an untransformed green one at (40, 8)
/// stays 16 wide.
#[test]
fn ui_render_transforms_move_the_drawn_quad() {
    let mut scaled = UiQuad::new([8.0, 8.0, 16.0, 16.0], UiPaint::Solid([1.0, 0.0, 0.0, 1.0]));
    scaled.transform = [2.0, 0.0, 0.0, 2.0, -16.0, -16.0];
    let plain = UiQuad::new(
        [40.0, 8.0, 16.0, 16.0],
        UiPaint::Solid([0.0, 1.0, 0.0, 1.0]),
    );
    let list = UiDrawList {
        quads: vec![scaled, plain],
        textures: Vec::new(),
        post: Vec::new(),
        ..Default::default()
    };
    let Some(image) = draw(list) else {
        return;
    };
    assert_rgb(&image, 2, 2, [1, 0, 0]);
    assert_rgb(&image, 30, 30, [1, 0, 0]);
    assert_rgb(&image, 34, 34, [0, 0, 0]);
    assert_rgb(&image, 41, 9, [0, 1, 0]);
    assert_rgb(&image, 58, 9, [0, 0, 0]);
}

/// GPU acceptance (M21 21.93, Godot's subtract canvas blend): over backdrops of white, sRGB 0.5
/// and sRGB 0.2, a box of linear colour c at opacity a leaves `dst − c·a` (linear, the engine's
/// UI blend space), checked within 2 of 255 on the readback; a mixed box after them mixes
/// again (its own blend run). Godot's non-HDR 2D canvas subtracts in sRGB (`dst_s − c_s·a`):
/// the measured gap for its default panel (c_s 0.1, a 0.6) is printed for the record.
#[test]
fn ui_subtract_blend_takes_its_colour_from_the_backdrop() {
    use concordia_api::UiBlend;
    use concordia_render_types::tonemap::{srgb_decode as decode, srgb_encode as encode};
    let backdrops = [1.0f32, 0.5, 0.2];
    let boxes = [(decode(0.1), 0.6f32), (0.5, 0.5)];
    let mut quads = Vec::new();
    for (i, b) in backdrops.iter().enumerate() {
        let x = i as f32 * 20.0;
        let lin = decode(*b);
        quads.push(UiQuad::new(
            [x, 0.0, 20.0, 64.0],
            UiPaint::Solid([lin, lin, lin, 1.0]),
        ));
        for (j, (c, a)) in boxes.iter().enumerate() {
            let mut q = UiQuad::new(
                [x, 8.0 + j as f32 * 24.0, 20.0, 16.0],
                UiPaint::Solid([*c, *c, *c, *a]),
            );
            q.blend = UiBlend::Subtract;
            quads.push(q);
        }
    }
    quads.push(UiQuad::new(
        [60.0, 0.0, 4.0, 4.0],
        UiPaint::Solid([1.0, 0.0, 0.0, 1.0]),
    ));
    let list = UiDrawList {
        quads,
        textures: Vec::new(),
        post: Vec::new(),
        ..Default::default()
    };
    // Mix, subtract × 2, alternating three times, then the red box's mix.
    assert_eq!(concordia_render::blend_runs(&list).len(), 7);
    let Some(image) = draw(list) else {
        return;
    };
    for (i, b) in backdrops.iter().enumerate() {
        let x = i as u32 * 20 + 10;
        for (j, (c, a)) in boxes.iter().enumerate() {
            let y = 16 + j as u32 * 24;
            let want = encode((decode(*b) - c * a).max(0.0)) * 255.0;
            let got = common::pixel(&image, x, y);
            assert!(
                (f32::from(got[0]) - want).abs() <= 2.0 && got[0] == got[1] && got[1] == got[2],
                "backdrop {b}, box ({c}, {a}): got {got:?}, want {want}"
            );
            if j == 0 {
                let godot = (b - 0.1 * a).max(0.0) * 255.0;
                eprintln!(
                    "subtract over sRGB {b}: engine {} (formula {want:.1}), Godot {godot:.1}",
                    got[0]
                );
            }
        }
    }
    assert_rgb(&image, 61, 1, [1, 0, 0]);
}

/// GPU acceptance (M21 21.96, ADR-0531): the UI's two blend spaces, read back. Columns 0–2 are
/// backdrops of sRGB 1, 0.5 and 0.2 under a subtract box (Godot's default panel: sRGB 0.1 at 0.6)
/// and an add box (sRGB 0.2 at 0.5); column 3 is black under 50% white (a mix) and a texture of
/// sRGB 128 at 50% (a nine-patch's quads). Linear (the default) blends decoded colour; sRGB
/// blends encoded colour as Godot's 2D canvas without `use_hdr_2d` does, giving 240, 112 and 36
/// for the subtracts (21.93 measured 254, 126 and 46 in linear) and 128 for the mix (linear 188).
#[test]
fn ui_blend_spaces_blend_linear_or_srgb_encoded_colour() {
    use concordia_api::{UiBlend, UiBlendSpace};
    use concordia_render_types::tonemap::{srgb_decode as decode, srgb_encode as encode};
    let backdrops = [1.0f32, 0.5, 0.2];
    let texel = 128.0 / 255.0;
    let solid = |rect, s: f32, a| {
        let l = decode(s);
        UiQuad::new(rect, UiPaint::Solid([l, l, l, a]))
    };
    let list = |space| {
        let mut quads = Vec::new();
        for (i, b) in backdrops.iter().enumerate() {
            let x = i as f32 * 16.0;
            quads.push(solid([x, 0.0, 16.0, 64.0], *b, 1.0));
            let mut sub = solid([x, 4.0, 16.0, 16.0], 0.1, 0.6);
            sub.blend = UiBlend::Subtract;
            let mut add = solid([x, 24.0, 16.0, 16.0], 0.2, 0.5);
            add.blend = UiBlend::Add;
            quads.extend([sub, add]);
        }
        quads.push(solid([48.0, 0.0, 16.0, 64.0], 0.0, 1.0));
        quads.push(solid([48.0, 4.0, 16.0, 16.0], 1.0, 0.5));
        quads.push(UiQuad::new(
            [48.0, 24.0, 16.0, 16.0],
            UiPaint::Texture {
                texture: 0,
                uv: [0.0, 0.0, 1.0, 1.0],
                tint: [1.0, 1.0, 1.0, 0.5],
            },
        ));
        let grey = UiTexture {
            key: 9,
            generation: 0,
            width: 2,
            height: 2,
            format: UiTextureFormat::Rgba8Srgb,
            pixels: [128u8, 128, 128, 255].repeat(4).into(),
            material: None,
        };
        UiDrawList {
            quads,
            textures: vec![grey],
            post: Vec::new(),
            space,
        }
    };
    let shown = |linear: f32| encode(linear.clamp(0.0, 1.0)) * 255.0;
    // Expected 8-bit values per space: a subtract and an add per backdrop, the mix, the texture.
    let expect = |space| {
        let mut want = Vec::new();
        for (i, b) in backdrops.iter().enumerate() {
            let x = i as u32 * 16 + 8;
            let (sub, add) = match space {
                UiBlendSpace::Srgb => (
                    (b - 0.1 * 0.6f32).max(0.0) * 255.0,
                    (b + 0.2 * 0.5f32).min(1.0) * 255.0,
                ),
                UiBlendSpace::Linear => (
                    shown(decode(*b) - decode(0.1) * 0.6),
                    shown(decode(*b) + decode(0.2) * 0.5),
                ),
            };
            want.extend([(x, 12, sub), (x, 32, add)]);
        }
        let (mix, tex) = match space {
            UiBlendSpace::Srgb => (0.5 * 255.0, texel * 0.5 * 255.0),
            UiBlendSpace::Linear => (shown(0.5), shown(decode(texel) * 0.5)),
        };
        want.extend([(56, 12, mix), (56, 32, tex)]);
        want
    };
    for space in [UiBlendSpace::Linear, UiBlendSpace::Srgb] {
        let Some(image) = draw(list(space)) else {
            return;
        };
        // Within 1 of 255 (rounding) in sRGB; 2 in linear (its 8-bit target re-encodes).
        let tolerance = match space {
            UiBlendSpace::Srgb => 1.0,
            UiBlendSpace::Linear => 2.0,
        };
        for (x, y, want) in expect(space) {
            let got = common::pixel(&image, x, y);
            eprintln!("{space:?} at ({x}, {y}): {} (want {want:.1})", got[0]);
            assert!(
                (f32::from(got[0]) - want).abs() <= tolerance
                    && got[0] == got[1]
                    && got[1] == got[2],
                "{space:?} at ({x}, {y}): got {got:?}, want {want:.1}"
            );
        }
    }
}
