//! The UI pass (ADR-0060): draw-list encoding (no GPU), the push constants' layout against
//! `ui.slang`, and goldens per feature (macOS GPU; skipped elsewhere unless required).
//!
//! Each quad is 40 floats: rect 0–3, clip 4–7, radii 8–11, border color 12–15, color/tint
//! 16–19, uv 20–23, gradient 24–27 (from, to | center, radius), mask 28–31 (center, start, cw),
//! 32 ccw, 33 border width, 34 opacity, 35 paint kind (0 none, 1 solid, 2 linear, 3 radial,
//! 4 texture, 5 glyph), 36 bindless texture, 37 first stop, 38 stop count, 39 flags (1 the
//! angular mask, 2 a border blended into the fill). Each stop is 8 floats: offset, three unused, then linear RGBA.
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
    }
}

#[test]
fn ui_quads_encode_to_forty_floats_and_stops_to_eight() {
    let mut solid = UiQuad::new([1.0, 2.0, 3.0, 4.0], UiPaint::Solid([0.1, 0.2, 0.3, 0.4]));
    solid.clip = [5.0, 6.0, 7.0, 8.0];
    solid.radius = [1.0, 2.0, 3.0, 4.0];
    solid.border = 2.0;
    solid.border_color = [0.5, 0.6, 0.7, 0.8];
    solid.opacity = 0.75;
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
    };
    let list = UiDrawList {
        quads: vec![solid, shaded, clipped, textured],
        textures: vec![green],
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
