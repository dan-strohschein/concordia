//! Sparx's sprites in the frame (M11 11.8): effects in the world simulate and draw through
//! `sparx.simulate`, `sparx.sort` and indirect sprite draws inside the translucent pass.

mod common;

use common::sparx::{Sprites, linear, play, steps};
use common::{Scene, pixel, renderer, unlit};
use concordia_assets::{AlphaMode, AssetRef, TextureData, TextureFormat};
use concordia_core::math::{Mat4, Quat, Vec3, Vec4};
use concordia_render::sparx::SpriteDraws;
use concordia_render::sparx::draw::{MeshPose, mesh_vertex, sprite_corners};
use concordia_render::vsm::ShadowTechnique;
use concordia_render::{Camera, Image, Msaa, Projection, Renderer, Tonemap};
use concordia_sparx::format::Facing;

const SIZE: u32 = 128;
const FOV: f32 = 0.8;

fn camera() -> Camera {
    Camera {
        projection: Projection::Perspective {
            fov_y: FOV,
            near: 0.1,
            far: 100.0,
        },
        msaa: Msaa::Off,
        exposure_ev100: (1.0f32 / 1.2).log2(),
        tonemap: Tonemap::Linear,
        clear: [0.0, 0.0, 0.0, 1.0],
        ..Camera::reference()
    }
}

/// A white unlit material (alpha 1).
fn white(scene: &mut Scene) -> AssetRef {
    scene.material("white", unlit([1.0; 4]))
}

/// A scene seen from `eye` toward the origin.
fn scene_from(eye: Vec3) -> Scene {
    let mut s = Scene::new();
    s.camera(eye, Vec3::ZERO, camera());
    s
}

/// Renders `scene` after queuing `n` particle steps.
fn render_after(r: &mut Renderer, scene: &mut Scene, n: u64) -> Image {
    steps(r, 1, n);
    scene.render(r, SIZE, SIZE)
}

fn luma(image: &Image, x: u32, y: u32) -> f32 {
    let p = pixel(image, x, y);
    (linear(p[0]) + linear(p[1]) + linear(p[2])) / 3.0
}

/// World point `p` in pixels for a camera at `eye` looking at the origin.
fn project(eye: Vec3, p: Vec3) -> [f32; 2] {
    let rotation = common::look_rotation(eye, Vec3::ZERO);
    let view = Mat4::from_rotation_translation(rotation, eye).inverse();
    let proj = camera().projection.matrix(1.0).unwrap();
    let clip = proj * view * Vec4::new(p.x, p.y, p.z, 1.0);
    let ndc = clip / clip.w;
    [
        (ndc.x * 0.5 + 0.5) * SIZE as f32,
        (0.5 - ndc.y * 0.5) * SIZE as f32,
    ]
}

/// The camera's right and up in world space.
fn camera_axes(eye: Vec3) -> [Vec3; 2] {
    let rotation = common::look_rotation(eye, Vec3::ZERO);
    [rotation * Vec3::X, rotation * Vec3::Y]
}

/// Signed distance (pixels) of `p` inside the convex quad `q` (positive inside).
fn inside(q: &[[f32; 2]; 4], p: [f32; 2]) -> f32 {
    let area: f32 = (0..4)
        .map(|i| {
            let (a, b) = (q[i], q[(i + 1) % 4]);
            a[0] * b[1] - b[0] * a[1]
        })
        .sum();
    let sign = area.signum();
    (0..4)
        .map(|i| {
            let (a, b) = (q[i], q[(i + 1) % 4]);
            let (ex, ey) = (b[0] - a[0], b[1] - a[1]);
            sign * (ex * (p[1] - a[1]) - ey * (p[0] - a[0])) / (ex * ex + ey * ey).sqrt()
        })
        .fold(f32::INFINITY, f32::min)
}

/// A sprite's silhouette matches its corners projected on the CPU (`sprite_corners`) facing the
/// camera, along its velocity, along a fixed axis and fixed in space (a custom facing, M21
/// 21.47), about its centre or a pivot: no pixel more than 1.5 px from the edge disagrees.
#[test]
fn sprite_faces_the_camera_and_velocity() {
    let Some(mut r) = renderer() else { return };
    let eye = Vec3::new(3.0, 2.0, 6.0);
    let velocity = Vec3::new(1.0, 1.0, 0.0);
    let centre = concordia_sparx::format::CENTRE;
    let custom = Facing::Custom {
        up: [0.0, 1.0, 0.0],
        normal: [1.0, 0.0, 1.0],
    };
    for (facing, pivot, text) in [
        (Facing::Camera, centre, "Camera"),
        (Facing::Velocity, centre, "Velocity"),
        (
            Facing::Axis([0.0, 0.0, 1.0]),
            centre,
            "Axis((0.0, 0.0, 1.0))",
        ),
        (
            custom,
            centre,
            "Custom(up: (0.0, 1.0, 0.0), normal: (1.0, 0.0, 1.0))",
        ),
        (Facing::Camera, [0.2, 1.0], "Camera, pivot: (0.2, 1.0)"),
        (
            custom,
            [0.0, 0.0],
            "Custom(up: (0.0, 1.0, 0.0), normal: (1.0, 0.0, 1.0)), pivot: (0.0, 0.0)",
        ),
    ] {
        let mut scene = scene_from(eye);
        let material = white(&mut scene);
        let sprites = Sprites {
            start: Vec3::new(0.3, -0.2, 0.1),
            velocity,
            size: [1.6, 0.7],
            renderer: format!(
                "blend: PremultipliedAlpha, lighting: Unlit, facing: {text}, sort: None"
            ),
            ..Sprites::default()
        };
        let effect = sprites.add(&mut scene, &material, "facing");
        let at = Vec3::new(0.0, 0.5, 0.0);
        // Each variant is a new instance: a reload would keep (and step on) the last one's
        // particles, moving the sprite off the one-step position the corners are computed at.
        play(&mut scene, &effect, at, common::sparx::fresh_generation());
        let image = render_after(&mut r, &mut scene, 1);
        let center = at + sprites.position(0, 1);
        let corners = sprite_corners(
            (center, sprites.size, 0.0),
            (facing, pivot),
            velocity,
            (eye, camera_axes(eye)),
        )
        .map(|c| project(eye, c));
        let mut bad = Vec::new();
        let mut covered = 0;
        for y in 0..SIZE {
            for x in 0..SIZE {
                let d = inside(&corners, [x as f32 + 0.5, y as f32 + 0.5]);
                let gpu = pixel(&image, x, y)[0] > 128;
                covered += u32::from(gpu);
                if d.abs() > 1.5 && gpu != (d > 0.0) {
                    bad.push((x, y));
                }
            }
        }
        assert!(covered > 200, "{text}: the sprite covers {covered} pixels");
        assert!(
            bad.is_empty(),
            "{text}: {} pixels disagree with the CPU corners {corners:?}, e.g. {:?}",
            bad.len(),
            &bad[..bad.len().min(8)]
        );
    }
}

/// A 64 × 64 texture of 2 × 2 cells: red, green (top row), blue, white (bottom row).
fn cells() -> TextureData {
    let colors = [
        [255u8, 0, 0, 255],
        [0, 255, 0, 255],
        [0, 0, 255, 255],
        [255, 255, 255, 255],
    ];
    let mut px = Vec::new();
    for y in 0..64 {
        for x in 0..64 {
            px.extend(colors[(y / 32) * 2 + x / 32]);
        }
    }
    TextureData {
        width: 64,
        height: 64,
        format: TextureFormat::Rgba8Srgb,
        mips: vec![px],
    }
}

/// A 2 × 2 flipbook shows cell `frame` (left to right, top to bottom) whatever the frame: the
/// sprite's centre has that cell's color.
#[test]
fn flipbook_frame_selects_the_right_cell() {
    let Some(mut r) = renderer() else { return };
    let expected = [
        [1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, 0.0, 1.0],
        [1.0, 1.0, 1.0],
    ];
    for (frame, want) in expected.iter().enumerate() {
        let mut scene = scene_from(Vec3::new(0.0, 0.0, 4.0));
        let texture = scene.assets.insert_texture("cells", cells());
        let material = scene.material(
            "flipbook",
            common::M1 {
                base_color_texture: Some(texture),
                ..unlit([1.0; 4])
            },
        );
        let sprites = Sprites {
            size: [2.0, 2.0],
            cell: Some(frame as u32),
            renderer: "blend: PremultipliedAlpha, lighting: Unlit, facing: Camera, sort: None, flipbook: Some((columns: 2, rows: 2))".into(),
            ..Sprites::default()
        };
        let effect = sprites.add(&mut scene, &material, "flipbook");
        // Each variant is a new instance, not a reload of the last one.
        play(
            &mut scene,
            &effect,
            Vec3::ZERO,
            common::sparx::fresh_generation(),
        );
        let image = render_after(&mut r, &mut scene, 1);
        let p = pixel(&image, SIZE / 2, SIZE / 2);
        let got = [linear(p[0]), linear(p[1]), linear(p[2])];
        for c in 0..3 {
            assert!(
                (got[c] - want[c]).abs() < 0.05,
                "frame {frame}: centre {got:?}, cell color {want:?}"
            );
        }
    }
}

/// A soft sprite in front of an opaque wall fades with its distance from the wall over the fade
/// distance: none of it at the surface, half at half the distance, all of it beyond.
#[test]
fn soft_fade_reaches_zero_at_the_surface() {
    let Some(mut r) = renderer() else { return };
    let fade = 1.0;
    let measure = |r: &mut Renderer, gap: f32| {
        let mut scene = scene_from(Vec3::new(0.0, 0.0, 5.0));
        let wall = scene.material("wall", unlit([0.0, 0.0, 0.0, 1.0]));
        scene.mesh(
            "cube",
            wall,
            Vec3::new(0.0, 0.0, -0.5),
            Quat::IDENTITY,
            Vec3::new(8.0, 8.0, 1.0),
        );
        let material = white(&mut scene);
        let sprites = Sprites {
            start: Vec3::new(0.0, 0.0, gap),
            size: [1.0, 1.0],
            renderer: format!(
                "blend: Additive, lighting: Unlit, facing: Camera, sort: None, soft_fade: Some({fade:?})"
            ),
            ..Sprites::default()
        };
        let effect = sprites.add(&mut scene, &material, "soft");
        // Each variant is a new instance, not a reload of the last one.
        play(
            &mut scene,
            &effect,
            Vec3::ZERO,
            common::sparx::fresh_generation(),
        );
        let image = render_after(r, &mut scene, 1);
        luma(&image, SIZE / 2, SIZE / 2)
    };
    // The prepass draws the normals target without VSM and depth only with it.
    for technique in [ShadowTechnique::csm, ShadowTechnique::vsm] {
        r.set_shadows(technique);
        let at_surface = measure(&mut r, 0.004);
        let half = measure(&mut r, 0.5);
        let beyond = measure(&mut r, 2.0);
        eprintln!(
            "soft fade ({technique:?}): {at_surface} at the surface, {half} at half, {beyond} beyond"
        );
        assert!(
            at_surface < 0.02,
            "{technique:?}: at the surface: {at_surface}"
        );
        assert!(
            (half - 0.5).abs() < 0.05,
            "{technique:?}: at half the distance: {half}"
        );
        assert!(
            beyond > 0.97,
            "{technique:?}: beyond the distance: {beyond}"
        );
    }
}

/// Two overlapping sprites of one sorted emitter, the far one blue and the near one red, half
/// transparent: the near one ends on top whichever id it has; unsorted, the later id does.
/// At equal depths the higher id draws last (ties broken by `Id`).
#[test]
fn sprites_sort_back_to_front_within_an_emitter() {
    let Some(mut r) = renderer() else { return };
    let red = [0.8, 0.0, 0.0, 0.6];
    let blue = [0.0, 0.0, 0.8, 0.6];
    let mut centre = |near_first: bool, sort: &str, step_z: f32| {
        let mut scene = scene_from(Vec3::new(0.0, 0.0, 5.0));
        let material = white(&mut scene);
        let (start, even, odd) = match near_first {
            true => (Vec3::new(0.0, 0.0, 0.5), red, blue),
            false => (Vec3::new(0.0, 0.0, -0.5), blue, red),
        };
        let sprites = Sprites {
            count: 2,
            start,
            step: Vec3::new(0.0, 0.0, if near_first { -step_z } else { step_z }),
            size: [1.5, 1.5],
            even,
            odd,
            renderer: format!(
                "blend: PremultipliedAlpha, lighting: Unlit, facing: Camera, sort: {sort}"
            ),
            ..Sprites::default()
        };
        let effect = sprites.add(&mut scene, &material, "pair");
        // Each variant is a new instance, not a reload of the last one.
        play(
            &mut scene,
            &effect,
            Vec3::ZERO,
            common::sparx::fresh_generation(),
        );
        let p = pixel(&render_after(&mut r, &mut scene, 1), SIZE / 2, SIZE / 2);
        (linear(p[0]), linear(p[2]))
    };
    for near_first in [true, false] {
        let (red_c, blue_c) = centre(near_first, "ViewDepth", 1.0);
        assert!(
            red_c > 1.5 * blue_c,
            "sorted, near first {near_first}: red {red_c}, blue {blue_c}"
        );
    }
    // Unsorted: id 1 (the far blue one here) draws over id 0.
    let (red_c, blue_c) = centre(true, "None", 1.0);
    assert!(blue_c > 1.5 * red_c, "unsorted: red {red_c}, blue {blue_c}");
    // Equal depths: id 1 draws last.
    let (red_c, blue_c) = centre(true, "ViewDepth", 0.0);
    assert!(blue_c > 1.5 * red_c, "tied: red {red_c}, blue {blue_c}");
}

/// A sprite between two glass panels draws between them (V5): the centre pixel matches
/// compositing far panel, sprite, near panel back to front, not the sprite before or after both.
#[test]
fn particles_sort_with_translucent_surfaces() {
    let Some(mut r) = renderer() else { return };
    let near = [0.8, 0.0, 0.0, 0.5];
    let far = [0.0, 0.0, 0.8, 0.5];
    let spark = [0.0, 0.8, 0.0, 0.5];
    for sprite_z in [0.0f32, 1.5, -1.5] {
        let mut scene = scene_from(Vec3::new(0.0, 0.0, 6.0));
        for (name, color, z) in [("near", near, 1.0), ("far", far, -1.0)] {
            let mut m = unlit(color);
            m.alpha_mode = AlphaMode::Blend;
            m.double_sided = true;
            let m = scene.material(name, m);
            scene.mesh(
                "plane",
                m,
                Vec3::new(0.0, 0.0, z),
                Quat::from_rotation_x(std::f32::consts::FRAC_PI_2),
                Vec3::splat(3.0),
            );
        }
        let material = white(&mut scene);
        let sprites = Sprites {
            size: [1.0, 1.0],
            even: spark,
            renderer: "blend: PremultipliedAlpha, lighting: Unlit, facing: Camera, sort: ViewDepth"
                .into(),
            ..Sprites::default()
        };
        let effect = sprites.add(&mut scene, &material, "spark");
        play(&mut scene, &effect, Vec3::new(0.0, 0.0, sprite_z), 0);
        let p = pixel(&render_after(&mut r, &mut scene, 1), SIZE / 2, SIZE / 2);
        let got = [linear(p[0]), linear(p[1]), linear(p[2])];
        let over = |under: [f32; 3], c: [f32; 4]| -> [f32; 3] {
            [0, 1, 2].map(|i| c[i] * c[3] + under[i] * (1.0 - c[3]))
        };
        let order: Vec<[f32; 4]> = match sprite_z {
            z if z > 1.0 => vec![far, near, spark],
            z if z < -1.0 => vec![spark, far, near],
            _ => vec![far, spark, near],
        };
        let want = order.into_iter().fold([0.0; 3], over);
        for c in 0..3 {
            assert!(
                (got[c] - want[c]).abs() < 0.03,
                "sprite at z {sprite_z}: {got:?}, composited back to front {want:?}"
            );
        }
    }
}

/// Two glass panels with a sprite between them and one in front of both: two runs of particle
/// draws in the forward pass, the near panel drawn between them.
fn sprites_around_glass() -> Scene {
    let mut scene = scene_from(Vec3::new(0.0, 0.0, 6.0));
    for (name, color, z) in [
        ("near", [0.8, 0.0, 0.0, 0.5], 1.0),
        ("far", [0.0, 0.0, 0.8, 0.5], -1.0),
    ] {
        let mut m = unlit(color);
        m.alpha_mode = AlphaMode::Blend;
        m.double_sided = true;
        let m = scene.material(name, m);
        scene.mesh(
            "plane",
            m,
            Vec3::new(0.0, 0.0, z),
            Quat::from_rotation_x(std::f32::consts::FRAC_PI_2),
            Vec3::splat(3.0),
        );
    }
    let material = white(&mut scene);
    for (name, z) in [("between", 0.0f32), ("before", 1.5)] {
        let sprites = Sprites {
            size: [1.0, 1.0],
            even: [0.0, 0.8, 0.0, 0.5],
            renderer: "blend: PremultipliedAlpha, lighting: Unlit, facing: Camera, sort: ViewDepth"
                .into(),
            ..Sprites::default()
        };
        let effect = sprites.add(&mut scene, &material, name);
        play(&mut scene, &effect, Vec3::new(0.0, 0.0, z), 0);
    }
    scene
}

/// Perf mode times each run of particle draws in the forward pass in its own draw-timer span
/// (`sparx.draw`), in place: a sprite between two glass panels and one in front of both give two
/// spans (the near panel draws between them), and the image is byte-identical to the untimed
/// frame's, so the order against glass is unchanged (V5). Devices that can't time draws inside a
/// pass (Apple GPUs) record no span.
#[test]
fn perf_mode_times_particle_draw_spans_in_place() {
    let Some(mut r) = renderer() else { return };
    let mut scene = sprites_around_glass();
    steps(&mut r, 1, 1);
    let size = (SIZE, SIZE);
    let (untimed, _) = common::render_timed(&mut r, &mut scene, size);
    r.set_perf_mode(true);
    let (timed, timing) = common::render_timed(&mut r, &mut scene, size);
    assert!(
        untimed.rgba == timed.rgba,
        "timing the draws changed the image"
    );
    let names = r.stats().timed_passes;
    let draw = concordia_render::sparx::DRAW_SPAN;
    let spans: Vec<f64> = timing
        .scopes
        .iter()
        .filter(|s| names.get(s.scope.0 as usize).is_some_and(|n| n == draw))
        .map(|s| s.ms())
        .collect();
    let summed = concordia_render::perf::pass_times(&names, &timing)
        .into_iter()
        .filter(|p| p.name == draw)
        .map(|p| p.gpu_ms)
        .collect::<Vec<_>>();
    match r.device().caps().timestamp_granularity.times_draws() {
        true => {
            assert_eq!(
                spans.len(),
                2,
                "one span per run of particle draws: {names:?}"
            );
            assert!(spans.iter().sum::<f64>() > 0.0, "{spans:?}");
            assert_eq!(
                summed,
                vec![spans.iter().sum::<f64>()],
                "one summed pass time"
            );
        }
        false => assert!(spans.is_empty(), "no span without draw timing: {names:?}"),
    }
}

/// The vertex-pulling check (V2): sprites drawn by `DrawIndirect` from the finalized arguments
/// give the same image as the same particles drawn directly with their alive counts.
#[test]
fn draw_indirect_matches_direct_draw() {
    let Some(mut r) = renderer() else { return };
    let mut scene = scene_from(Vec3::new(0.0, 1.0, 6.0));
    let material = white(&mut scene);
    let sprites = Sprites {
        count: 24,
        start: Vec3::new(-2.0, -1.0, -1.0),
        step: Vec3::new(0.17, 0.09, 0.08),
        size: [0.4, 0.3],
        even: [0.9, 0.5, 0.2, 0.7],
        odd: [0.2, 0.6, 0.9, 0.7],
        renderer: "blend: PremultipliedAlpha, lighting: Unlit, facing: Camera, sort: ViewDepth"
            .into(),
        ..Sprites::default()
    };
    let effect = sprites.add(&mut scene, &material, "many");
    play(&mut scene, &effect, Vec3::ZERO, 0);
    play(&mut scene, &effect, Vec3::new(1.0, 0.5, 0.0), 0);
    let indirect = render_after(&mut r, &mut scene, 1);
    r.set_sprite_draws(SpriteDraws::Direct);
    let direct = scene.render(&mut r, SIZE, SIZE);
    r.set_sprite_draws(SpriteDraws::Indirect);
    let lit = indirect
        .rgba
        .chunks(4)
        .filter(|p| p[0] > 10 || p[2] > 10)
        .count();
    assert!(lit > 500, "the sprites cover {lit} pixels");
    assert_eq!(
        indirect.rgba, direct.rgba,
        "indirect and direct draws differ"
    );
}

/// A scene without effects records no Sparx pass, and renders byte for byte as it did before an
/// effect was added to it and removed again.
#[test]
fn no_effects_render_byte_identical_to_before() {
    let Some(mut r) = renderer() else { return };
    let mut scene = scene_from(Vec3::new(0.0, 1.0, 6.0));
    let floor = scene.material("floor", unlit([0.4, 0.5, 0.6, 1.0]));
    scene.mesh(
        "cube",
        floor,
        Vec3::new(0.0, -1.0, 0.0),
        Quat::IDENTITY,
        Vec3::new(6.0, 0.2, 6.0),
    );
    let before = scene.render(&mut r, SIZE, SIZE);
    let sparx = |r: &Renderer| {
        r.stats()
            .passes
            .iter()
            .filter(|p| p.starts_with("sparx."))
            .cloned()
            .collect::<Vec<_>>()
    };
    assert!(
        sparx(&r).is_empty(),
        "passes without effects: {:?}",
        sparx(&r)
    );
    let material = white(&mut scene);
    let effect = Sprites::default().add(&mut scene, &material, "brief");
    let entity = play(&mut scene, &effect, Vec3::ZERO, 0);
    let with = render_after(&mut r, &mut scene, 1);
    assert!(
        sparx(&r).contains(&"sparx.simulate".to_owned()),
        "{:?}",
        sparx(&r)
    );
    assert_ne!(with.rgba, before.rgba, "the effect draws");
    scene.world.despawn(entity).unwrap();
    let after = scene.render(&mut r, SIZE, SIZE);
    assert!(
        sparx(&r).is_empty(),
        "passes after the effect went: {:?}",
        sparx(&r)
    );
    assert_eq!(
        before.rgba, after.rgba,
        "the scene changed after an effect came and went"
    );
}

/// Golden: two layers of half-transparent sprites, sorted, the layers crossing at equal depths
/// (ties by `Id`). Blessed on Metal (the M3 Pro).
#[test]
fn sorted_alpha_sprites_draw_back_to_front() {
    let Some(mut r) = renderer() else { return };
    let mut scene = scene_from(Vec3::new(0.0, 0.5, 5.0));
    let material = white(&mut scene);
    let sprites = Sprites {
        count: 16,
        start: Vec3::new(-1.5, -0.5, -1.5),
        step: Vec3::new(0.2, 0.06, 0.2),
        size: [0.9, 0.9],
        even: [0.9, 0.3, 0.1, 0.6],
        odd: [0.1, 0.4, 0.9, 0.6],
        renderer: "blend: PremultipliedAlpha, lighting: Unlit, facing: Camera, sort: ViewDepth"
            .into(),
        ..Sprites::default()
    };
    let effect = sprites.add(&mut scene, &material, "layers");
    play(&mut scene, &effect, Vec3::ZERO, 0);
    let image = render_after(&mut r, &mut scene, 1);
    common::golden_in("m11_sparx", "sprite_sorted_alpha", &image);
}

/// Goldens of the sprite renderer: additive camera-facing sprites, velocity-stretched sprites
/// and a flipbook. Blessed on Metal (the M3 Pro).
#[test]
fn renderer_goldens() {
    let Some(mut r) = renderer() else { return };
    let mut images = Vec::new();
    for (name, renderer, velocity) in [
        (
            "sprite_additive",
            "blend: Additive, lighting: Unlit, facing: Camera, sort: None",
            Vec3::ZERO,
        ),
        (
            "sprite_velocity",
            "blend: PremultipliedAlpha, lighting: Unlit, facing: Velocity, sort: ViewDepth",
            Vec3::new(1.0, 2.0, 0.0),
        ),
        (
            "sprite_clip",
            "blend: AlphaClip, lighting: Unlit, facing: Camera, sort: None",
            Vec3::ZERO,
        ),
    ] {
        let mut scene = scene_from(Vec3::new(0.0, 0.5, 5.0));
        let material = white(&mut scene);
        let sprites = Sprites {
            count: 12,
            start: Vec3::new(-1.6, -0.8, 0.0),
            step: Vec3::new(0.3, 0.15, -0.1),
            velocity,
            size: [0.5, 0.25],
            even: [0.9, 0.6, 0.2, 0.7],
            odd: [0.3, 0.8, 0.4, 0.4],
            renderer: renderer.into(),
            ..Sprites::default()
        };
        let effect = sprites.add(&mut scene, &material, name);
        play(&mut scene, &effect, Vec3::ZERO, 0);
        images.push((name, render_after(&mut r, &mut scene, 1)));
    }
    let refs: Vec<(&str, &Image)> = images.iter().map(|(n, i)| (*n, i)).collect();
    common::assert_goldens_in("m11_sparx", &refs);
}

/// Bright pixels (any channel over 128) in `image`.
fn bright(image: &Image) -> usize {
    image
        .rgba
        .chunks(4)
        .filter(|p| p[0] > 128 || p[1] > 128 || p[2] > 128)
        .count()
}

/// Renders `frames` frames of one particle step each (steps numbered from 1), calling `each`
/// with the frame number before it renders; returns the last image.
fn run_frames(
    r: &mut Renderer,
    scene: &mut Scene,
    frames: u64,
    mut each: impl FnMut(&mut Scene, u64),
) -> Image {
    let mut image = None;
    for f in 1..=frames {
        each(scene, f);
        steps(r, f, 1);
        image = Some(scene.render(r, SIZE, SIZE));
    }
    image.unwrap()
}

/// The real frame binds the camera prepass's depth to `scene_depth`: a world-space sprite falling
/// onto an opaque floor through `collide_depth` comes to rest on it (visible); without the module
/// it falls through and the floor hides it.
#[test]
fn real_frame_binds_the_scene_depth() {
    let Some(mut r) = renderer() else { return };
    let mut visible = |collide: bool| {
        let mut scene = scene_from(Vec3::new(0.0, 2.0, 6.0));
        let floor = scene.material("floor", unlit([0.05, 0.05, 0.05, 1.0]));
        scene.mesh(
            "cube",
            floor,
            Vec3::new(0.0, -0.5, 0.0),
            Quat::IDENTITY,
            Vec3::new(10.0, 1.0, 10.0),
        );
        let material = white(&mut scene);
        let update = match collide {
            true => {
                r#", (module: "builtin:vfx-module/gravity"), (module: "builtin:vfx-module/collide_depth", args: { "restitution": Lit(F32(0.0)) })"#
            }
            false => r#", (module: "builtin:vfx-module/gravity")"#,
        };
        let sprites = Sprites {
            start: Vec3::new(0.0, 2.0, 0.0),
            size: [0.5, 0.5],
            sim_space: "World",
            update_more: update.into(),
            renderer: "blend: PremultipliedAlpha, lighting: Unlit, facing: Camera, sort: None"
                .into(),
            ..Sprites::default()
        };
        let effect = sprites.add(&mut scene, &material, &format!("drop_{collide}"));
        play(&mut scene, &effect, Vec3::ZERO, 0);
        bright(&run_frames(&mut r, &mut scene, 90, |_, _| {}))
    };
    let (with, without) = (visible(true), visible(false));
    eprintln!("scene_depth: {with} bright pixels with collide_depth, {without} without");
    // Its centre rests on the floor, so the upper half shows (a 0.5 m square at 6 m is ~140 px).
    assert!(with > 40, "the sprite rests on the floor: {with}");
    assert_eq!(without, 0, "without collision it falls through the floor");
}

/// The real frame feeds each effect entity's transform history to the `transform` interface: a
/// world-space burst with `inherit_velocity`, spawned while its entity moves along +x, drifts
/// right; with factor 0 it stays where it spawned, at the entity's place on its spawn step.
#[test]
fn real_frame_binds_the_transform_history() {
    let Some(mut r) = renderer() else { return };
    let mut centroid = |factor: f32| {
        let mut scene = scene_from(Vec3::new(0.0, 0.0, 8.0));
        let material = white(&mut scene);
        let sprites = Sprites {
            size: [0.4, 0.4],
            sim_space: "World",
            burst_at: 0.1,
            spawn_more: format!(
                r#", (module: "builtin:vfx-module/inherit_velocity", args: {{ "factor": Lit(F32({factor:?})) }})"#
            ),
            ..Sprites::default()
        };
        let effect = sprites.add(&mut scene, &material, &format!("drift_{factor}"));
        let entity = play(&mut scene, &effect, Vec3::ZERO, 0);
        // 3 m/s along +x: 0.05 m per 1/60 s tick.
        let image = run_frames(&mut r, &mut scene, 40, |scene, f| {
            let t = concordia_scene::builtin::Transform {
                translation: Vec3::new(0.05 * f as f32 - 1.5, 0.0, 0.0),
                rotation: Quat::IDENTITY,
                scale: Vec3::ONE,
            };
            scene.world.insert(entity, t).unwrap();
        });
        let (mut sum, mut n) = (0.0, 0.0);
        for y in 0..SIZE {
            for x in 0..SIZE {
                if pixel(&image, x, y)[0] > 128 {
                    sum += x as f32;
                    n += 1.0;
                }
            }
        }
        assert!(
            n > 20.0,
            "factor {factor}: the sprite is on screen ({n} pixels)"
        );
        sum / n
    };
    let (still, drifting) = (centroid(0.0), centroid(1.0));
    // The burst at 0.1 s spawns on step 6 or 7 (the window holding it), where the entity was.
    let spawned = project(
        Vec3::new(0.0, 0.0, 8.0),
        Vec3::new(0.05 * 6.5 - 1.5, 0.0, 0.0),
    )[0];
    eprintln!(
        "transform: centroid x {still} at factor 0 (spawned at {spawned}), {drifting} at factor 1"
    );
    assert!(
        (still + 0.5 - spawned).abs() < 2.0,
        "factor 0 stays where it spawned: {still} against {spawned}"
    );
    // About 3 m/s × 33 steps / 60 ≈ 1.6 m right at 8 m: well over 10 pixels.
    assert!(
        drifting > still + 10.0,
        "factor 1 drifts right: {drifting} against {still}"
    );
}

/// The centroid (pixels) of `image`'s bright pixels, and their count.
fn bright_centroid(image: &Image) -> ([f32; 2], f32) {
    let (mut sum, mut n) = ([0.0f32; 2], 0.0f32);
    for y in 0..SIZE {
        for x in 0..SIZE {
            if pixel(image, x, y)[0] > 128 {
                sum[0] += x as f32 + 0.5;
                sum[1] += y as f32 + 0.5;
                n += 1.0;
            }
        }
    }
    ([sum[0] / n.max(1.0), sum[1] / n.max(1.0)], n)
}

/// `Local` particles move with their entity, at draw time (11.8.1's instance matrix): a sprite
/// spawned at its entity, which then moves 1.5 m along +x, is drawn where the entity is now. A
/// `World` sprite of the same effect stays where it was spawned (the entity's place then).
#[test]
fn local_space_particles_follow_the_entity() {
    let Some(mut r) = renderer() else { return };
    let eye = Vec3::new(0.0, 0.0, 6.0);
    let mut drawn_at = |space: &'static str| {
        let mut scene = scene_from(eye);
        let material = white(&mut scene);
        let sprites = Sprites {
            size: [0.3, 0.3],
            sim_space: space,
            ..Sprites::default()
        };
        let effect = sprites.add(&mut scene, &material, &format!("follow_{space}"));
        let entity = play(&mut scene, &effect, Vec3::new(-1.0, 0.0, 0.0), 0);
        let image = run_frames(&mut r, &mut scene, 31, |scene, f| {
            let x = -1.0 + 0.05 * (f as f32 - 1.0);
            let t = concordia_scene::builtin::Transform {
                translation: Vec3::new(x, 0.0, 0.0),
                rotation: Quat::IDENTITY,
                scale: Vec3::ONE,
            };
            scene.world.insert(entity, t).unwrap();
        });
        let (at, n) = bright_centroid(&image);
        assert!(n > 20.0, "{space}: the sprite is on screen ({n} pixels)");
        at
    };
    let (local, world) = (drawn_at("Local"), drawn_at("World"));
    let (now, then) = (
        project(eye, Vec3::new(0.5, 0.0, 0.0)),
        project(eye, Vec3::new(-1.0, 0.0, 0.0)),
    );
    eprintln!("local at {local:?} (entity now {now:?}); world at {world:?} (spawn {then:?})");
    assert!(
        (local[0] - now[0]).abs() < 1.5 && (local[1] - now[1]).abs() < 1.5,
        "a Local sprite follows its entity: drawn at {local:?}, the entity is at {now:?}"
    );
    assert!(
        (world[0] - then[0]).abs() < 1.5 && (world[1] - then[1]).abs() < 1.5,
        "a World sprite stays where it spawned: drawn at {world:?}, spawned at {then:?}"
    );
}

const TINT: &str = r#"ModuleDescriptor(
    doc: "Colors each particle by a texture's centre.",
    interfaces: ["texture"],
    params: { "image": (default: U32(0), doc: "The texture's slot.", range: None, ty: U32) },
    reads: {},
    stages: [Spawn],
    writes: { "color": Float4 },
)"#;

const TINT_SLANG: &str = "void tint(in TintReads r, inout TintWrites w, TintParams p, SparxCtx ctx)
{
    w.color = sparx_texture_sample(ctx, p.image, float2(0.5, 0.5));
}
";

/// The real frame binds texture assets to the `texture` interface: a module coloring particles
/// from a solid green texture asset draws green sprites.
#[test]
fn real_frame_binds_texture_assets() {
    let Some(mut r) = renderer() else { return };
    let mut scene = scene_from(Vec3::new(0.0, 0.0, 4.0));
    let green = scene.assets.insert_texture(
        "green",
        TextureData {
            width: 4,
            height: 4,
            format: TextureFormat::Rgba8Srgb,
            mips: vec![[0u8, 255, 0, 255].repeat(16)],
        },
    );
    let tint = common::sparx::module(&mut scene.assets, "tint", TINT, TINT_SLANG);
    let material = white(&mut scene);
    let sprites = Sprites {
        size: [1.5, 1.5],
        spawn_more: format!(r#", (module: "{tint}", args: {{ "image": Texture("{green}") }})"#),
        ..Sprites::default()
    };
    let effect = sprites.add(&mut scene, &material, "tinted");
    play(&mut scene, &effect, Vec3::ZERO, 0);
    let p = pixel(&render_after(&mut r, &mut scene, 1), SIZE / 2, SIZE / 2);
    assert!(
        p[1] > 200 && p[0] < 30 && p[2] < 30,
        "the sprite takes the texture's green: {p:?}"
    );
}

/// Reports (never asserts, V10) the forward pass's GPU time drawing 250,000 additive sprites of
/// about 8 pixels at 1920 × 1080, against the same scene without them. Run with `--ignored`.
#[test]
#[ignore = "a measurement (V10): run by hand with --ignored --nocapture"]
fn sprite_draw_cost_is_reported() {
    let Some(mut r) = renderer() else { return };
    r.set_perf_mode(true);
    let mut scene = scene_from(Vec3::new(0.0, 0.0, 10.0));
    let material = white(&mut scene);
    // 8 px of 1080 at 10 m with a 0.8 rad field of view: 2 · 10 · tan 0.4 / 1080 · 8 m.
    let px8 = 2.0 * 10.0 * 0.4f32.tan() / 1080.0 * 8.0;
    let sprites = Sprites {
        count: 250_000,
        size: [px8, px8],
        even: [1.0, 0.9, 0.7, 0.2],
        odd: [0.7, 0.8, 1.0, 0.2],
        spawn_more: r#", (module: "builtin:vfx-module/spawn_box", args: { "extent": Lit(Float3((7.0, 4.0, 0.5))) })"#.into(),
        renderer: "blend: Additive, lighting: Unlit, facing: Camera, sort: None".into(),
        ..Sprites::default()
    };
    let effect = sprites.add(&mut scene, &material, "motes");
    let size = (1920, 1080);
    let without = common::median_pass_times(&mut r, &mut scene, size, 30);
    let entity = play(&mut scene, &effect, Vec3::ZERO, 0);
    steps(&mut r, 1, 1);
    let with = common::median_pass_times(&mut r, &mut scene, size, 30);
    let image = scene.render(&mut r, 1920, 1080);
    let lit = image.rgba.chunks(4).filter(|p| p[0] > 0).count();
    scene.world.despawn(entity).unwrap();
    let forward =
        |t: &std::collections::BTreeMap<String, f64>| t.get("forward").copied().unwrap_or(f64::NAN);
    eprintln!(
        "250k additive 8 px sprites at 1080p ({:?}): forward {:.3} ms with, {:.3} ms without: {:.3} ms for the sprites; frame {:.3} against {:.3} ms; {lit} pixels lit",
        common::backend(),
        forward(&with),
        forward(&without),
        forward(&with) - forward(&without),
        with["frame"],
        without["frame"],
    );
}

/// The replay measurement pass (M7 7.0b2): in a timed perf frame where draws can't be timed in
/// place (or with the switch on, to check it here), `sparx.draw_replay` re-issues the particle
/// draws into scratch targets. It leaves the frame's image byte-identical, runs only in timed
/// frames (never with perf mode off, nor where passes can't be timed), and is timed.
#[test]
fn draw_replay_runs_only_in_timed_frames_and_leaves_the_image_unchanged() {
    let Some(mut r) = renderer() else { return };
    let replay = concordia_render::sparx::REPLAY_PASS;
    let mut scene = sprites_around_glass();
    steps(&mut r, 1, 1);
    let size = (SIZE, SIZE);
    let has_replay = |r: &Renderer| r.stats().passes.iter().any(|p| p == replay);
    r.set_draw_replay(true);
    let (untimed, _) = common::render_timed(&mut r, &mut scene, size);
    assert!(
        !has_replay(&r),
        "no replay without perf mode: {:?}",
        r.stats().passes
    );
    r.set_perf_mode(true);
    let (replayed, timing) = common::render_timed(&mut r, &mut scene, size);
    assert!(
        has_replay(&r),
        "a timed frame replays: {:?}",
        r.stats().passes
    );
    assert!(
        untimed.rgba == replayed.rgba,
        "the replay changed the image"
    );
    let times = concordia_render::perf::pass_times(&r.stats().timed_passes, &timing);
    let ms = times.iter().find(|p| p.name == replay).map(|p| p.gpu_ms);
    assert!(
        ms.is_some_and(|ms| ms > 0.0),
        "the replay is timed: {times:?}"
    );
    if r.device().caps().timestamp_granularity.times_draws() {
        r.set_draw_replay(false);
        let (native, _) = common::render_timed(&mut r, &mut scene, size);
        assert!(!has_replay(&r), "draws timed in place need no replay");
        assert!(untimed.rgba == native.rgba);
    }
    let mask = concordia_rhi::CapsMask {
        timestamps: true,
        ..Default::default()
    };
    let Some(mut masked) = common::renderer_masked(&mask) else {
        return;
    };
    masked.set_perf_mode(true);
    masked.set_draw_replay(true);
    steps(&mut masked, 1, 1);
    let (unreplayed, _) = common::render_timed(&mut masked, &mut scene, size);
    assert!(
        !has_replay(&masked),
        "no replay where passes can't be timed"
    );
    assert!(untimed.rgba == unreplayed.rgba);
}

/// The draw spans' own cost (reported): `panes` sprites each between glass panes, so the forward
/// pass has `panes` particle spans, timed with and without the spans in alternating frames (perf
/// mode both times); the median of adjacent pairs' forward-pass difference over the span count.
#[test]
#[ignore = "a measurement: run by hand with --ignored --nocapture"]
fn draw_span_overhead_is_reported() {
    let Some(mut r) = renderer() else { return };
    if !r.device().caps().timestamp_granularity.times_draws() {
        eprintln!("this device doesn't time draws: no spans to measure");
        return;
    }
    r.set_perf_mode(true);
    let panes = 32;
    let mut scene = scene_from(Vec3::new(0.0, 0.0, 40.0));
    let material = white(&mut scene);
    for i in 0..panes {
        let z = -(i as f32);
        // A material each, so the panes don't batch into one instanced draw.
        let mut glass = unlit([0.2, 0.3, 0.8, 0.3]);
        glass.alpha_mode = AlphaMode::Blend;
        glass.double_sided = true;
        let glass = scene.material(&format!("glass{i}"), glass);
        scene.mesh(
            "plane",
            glass,
            Vec3::new(0.0, 0.0, z),
            Quat::from_rotation_x(std::f32::consts::FRAC_PI_2),
            Vec3::splat(6.0),
        );
        let sprites = Sprites {
            size: [0.5, 0.5],
            renderer: "blend: PremultipliedAlpha, lighting: Unlit, facing: Camera, sort: ViewDepth"
                .into(),
            ..Sprites::default()
        };
        let effect = sprites.add(&mut scene, &material, &format!("spark{i}"));
        play(&mut scene, &effect, Vec3::new(0.0, 0.0, z - 0.5), 0);
    }
    steps(&mut r, 1, 1);
    let size = (1920, 1080);
    let mut forward = |r: &mut Renderer, spans: bool| {
        r.set_draw_timers(spans);
        let (_, timing) = common::render_timed(r, &mut scene, size);
        let names = r.stats().timed_passes;
        let n = names
            .iter()
            .filter(|n| *n == concordia_render::sparx::DRAW_SPAN)
            .count();
        let times = concordia_render::perf::pass_times(&names, &timing);
        let ms = |name: &str| {
            times
                .iter()
                .find(|p| p.name == name)
                .map_or(f64::NAN, |p| p.gpu_ms)
        };
        (ms("forward"), ms(concordia_render::sparx::DRAW_SPAN), n)
    };
    for _ in 0..30 {
        forward(&mut r, true);
    }
    let (mut diffs, mut ratios, mut draws, mut spans) = (Vec::new(), Vec::new(), Vec::new(), 0);
    for pair in 0..150 {
        let first = pair % 2 == 0;
        let a = forward(&mut r, first);
        let b = forward(&mut r, !first);
        let (on, off) = if first { (a, b) } else { (b, a) };
        diffs.push(on.0 - off.0);
        ratios.push(on.0 / off.0);
        draws.push(on.1);
        spans = on.2;
    }
    let median = |v: &mut Vec<f64>| {
        v.sort_by(f64::total_cmp);
        v[v.len() / 2]
    };
    let (diff, ratio, draw) = (median(&mut diffs), median(&mut ratios), median(&mut draws));
    assert!(
        spans > panes / 2,
        "the panes split the particles into spans: {spans}"
    );
    eprintln!(
        "{spans} draw spans in the forward pass ({:?}, 1920x1080): forward {:+.4} ms with the \
         spans ({ratio:.4}x), {:.2} µs a span; the spans sum to {draw:.4} ms",
        common::backend(),
        diff,
        diff * 1000.0 / spans.max(1) as f64,
    );
}

/// A matte white lit material (one rough slab, no specular).
fn matte(scene: &mut Scene) -> AssetRef {
    scene.material(
        "matte",
        common::M1 {
            metallic: 0.0,
            roughness: 1.0,
            ..common::M1::default()
        },
    )
}

/// A shadow-casting sun travelling along `travel`.
fn shadowing_sun(scene: &mut Scene, travel: Vec3, lux: f32) {
    let rotation = Quat::from_rotation_arc(Vec3::NEG_Z, travel.normalize());
    let id = scene.entity(Vec3::ZERO, rotation, Vec3::ONE);
    scene
        .world
        .insert(
            id,
            concordia_render::DirectionalLight {
                illuminance_lux: lux,
                shadows: Some(Default::default()),
                ..Default::default()
            },
        )
        .unwrap();
}

/// Mean linear luminance over columns `xs` of rows `ys`.
fn mean_luma(image: &Image, ys: std::ops::Range<u32>, xs: std::ops::Range<u32>) -> f32 {
    let mut sum = 0.0;
    let mut n = 0.0;
    for y in ys {
        for x in xs.clone() {
            sum += luma(image, x, y);
            n += 1.0;
        }
    }
    sum / n
}

/// Lit smoke receives the sun's shadow (V6, V8): a row of lit sprites under a slab that shades
/// its right half is darker there, on VSM and on CSM; unlit, the halves match.
#[test]
fn lit_smoke_darkens_in_shadow() {
    let Some(mut r) = renderer() else { return };
    let scene_for = |lighting: &str| {
        let mut scene = scene_from(Vec3::new(0.0, 1.0, 6.0));
        let roof = scene.material("roof", unlit([0.0, 0.0, 0.0, 1.0]));
        scene.mesh(
            "cube",
            roof,
            Vec3::new(2.5, 2.0, 0.0),
            Quat::IDENTITY,
            Vec3::new(5.0, 0.1, 6.0),
        );
        shadowing_sun(&mut scene, Vec3::new(0.0, -1.0, -0.5), 3.0);
        let material = matte(&mut scene);
        let sprites = Sprites {
            count: 9,
            start: Vec3::new(-2.0, 0.0, 0.0),
            step: Vec3::new(0.5, 0.0, 0.0),
            size: [0.6, 0.6],
            even: [0.9, 0.9, 0.9, 0.8],
            odd: [0.9, 0.9, 0.9, 0.8],
            renderer: format!(
                "blend: PremultipliedAlpha, lighting: {lighting}, facing: Camera, sort: ViewDepth"
            ),
            ..Sprites::default()
        };
        let effect = sprites.add(&mut scene, &material, &format!("smoke_{lighting}"));
        play(&mut scene, &effect, Vec3::ZERO, 0);
        scene
    };
    // The sprites span about columns 7..121 (x from −2.3 to 2.3 m at 6 m); the slab shades x > 0
    // (columns past 64).
    let (left, right) = (18..46, 82..110);
    let rows = 60..72;
    for technique in [ShadowTechnique::csm, ShadowTechnique::vsm] {
        r.set_shadows(technique);
        let mut lit = scene_for("Lit");
        let image = render_after(&mut r, &mut lit, 1);
        let (sunny, shaded) = (
            mean_luma(&image, rows.clone(), left.clone()),
            mean_luma(&image, rows.clone(), right.clone()),
        );
        eprintln!("{technique:?}: lit smoke {sunny} in the sun, {shaded} in shadow");
        assert!(
            sunny > 0.05,
            "{technique:?}: the sun lights the smoke: {sunny}"
        );
        assert!(
            shaded < 0.5 * sunny,
            "{technique:?}: shadowed {shaded} against {sunny}"
        );
        let mut unlit = scene_for("Unlit");
        let image = render_after(&mut r, &mut unlit, 1);
        let (a, b) = (
            mean_luma(&image, rows.clone(), left.clone()),
            mean_luma(&image, rows.clone(), right.clone()),
        );
        assert!(
            (a - b).abs() < 0.05 * a.max(b),
            "{technique:?}: unlit halves {a} and {b}"
        );
    }
}

/// Mean linear colour over columns `xs` of rows `ys`.
fn mean_rgb(image: &Image, ys: std::ops::Range<u32>, xs: std::ops::Range<u32>) -> Vec3 {
    let mut sum = Vec3::ZERO;
    let mut n = 0.0;
    for y in ys {
        for x in xs.clone() {
            let p = pixel(image, x, y);
            sum += Vec3::new(linear(p[0]), linear(p[1]), linear(p[2]));
            n += 1.0;
        }
    }
    sum / n
}

/// Lit smoke under tinted glass takes the glass's transmittance layer (M10 10.3): the half of a row
/// of lit sprites under a red glass slab (alpha 0.5) gets its hue × 0.5 of the sun, per channel,
/// against the half in the open, on VSM and on CSM.
#[test]
fn lit_smoke_under_tinted_glass_takes_its_tint() {
    let Some(mut r) = renderer() else { return };
    let scene_for = || {
        let mut scene = scene_from(Vec3::new(0.0, 1.0, 6.0));
        let mut glass = concordia_assets::Material::from_slab(concordia_assets::Slab {
            base_color: [0.9, 0.3, 0.1, 0.5],
            ..concordia_assets::Slab::default()
        });
        glass.alpha_mode = AlphaMode::Blend;
        glass.cull = concordia_assets::FaceCull::Disabled;
        let glass = scene.material("glass", glass);
        scene.mesh(
            "cube",
            glass,
            Vec3::new(2.5, 2.0, 0.0),
            Quat::IDENTITY,
            Vec3::new(5.0, 0.1, 6.0),
        );
        shadowing_sun(&mut scene, Vec3::new(0.0, -1.0, -0.5), 3.0);
        let material = matte(&mut scene);
        let sprites = Sprites {
            count: 9,
            start: Vec3::new(-2.0, 0.0, 0.0),
            step: Vec3::new(0.5, 0.0, 0.0),
            size: [0.6, 0.6],
            even: [0.9, 0.9, 0.9, 0.8],
            odd: [0.9, 0.9, 0.9, 0.8],
            renderer: "blend: PremultipliedAlpha, lighting: Lit, facing: Camera, sort: ViewDepth"
                .into(),
            ..Sprites::default()
        };
        let effect = sprites.add(&mut scene, &material, "tinted_smoke");
        play(&mut scene, &effect, Vec3::ZERO, 0);
        scene
    };
    let (left, right) = (18..46, 82..110);
    let rows = 60..72;
    // Two slab faces (a cube) over the right half: (hue × 0.5)².
    let hue = Vec3::new(1.0, 1.0 / 3.0, 1.0 / 9.0) * 0.5;
    let want = hue * hue;
    for technique in [ShadowTechnique::csm, ShadowTechnique::vsm] {
        r.set_shadows(technique);
        let image = render_after(&mut r, &mut scene_for(), 1);
        let (open, under) = (
            mean_rgb(&image, rows.clone(), left.clone()),
            mean_rgb(&image, rows.clone(), right.clone()),
        );
        let through = under / open;
        eprintln!("{technique:?}: lit smoke {open} in the open, {under} under glass: {through}");
        assert!(open.min_element() > 0.02, "{technique:?}: lit: {open}");
        assert!(
            (through - want).abs().max_element() <= 0.03,
            "{technique:?}: through {through}, want {want}"
        );
    }
}

/// Lit sprites near a point light are brighter than those far from it (the clustered lights).
#[test]
fn lit_particles_receive_clustered_lights() {
    let Some(mut r) = renderer() else { return };
    let image = clustered_scene(&mut r);
    // The light stands in front of the row's left end (column ~14); the right end is ~114.
    let (near, far) = (
        mean_luma(&image, 58..70, 10..20),
        mean_luma(&image, 58..70, 108..118),
    );
    eprintln!("clustered: {near} near the light, {far} far");
    assert!(near > 0.05 && near > 4.0 * far, "near {near}, far {far}");
}

/// A row of lit sprites with a point light at its left end.
fn clustered_scene(r: &mut Renderer) -> Image {
    let mut scene = scene_from(Vec3::new(0.0, 1.0, 6.0));
    let light = scene.entity(Vec3::new(-2.0, 0.0, 1.0), Quat::IDENTITY, Vec3::ONE);
    scene
        .world
        .insert(
            light,
            concordia_render::PointLight {
                color: [1.0, 0.8, 0.6],
                intensity_lumens: 60.0,
                range: 4.0,
                ..Default::default()
            },
        )
        .unwrap();
    let material = matte(&mut scene);
    let sprites = Sprites {
        count: 9,
        start: Vec3::new(-2.0, 0.0, 0.0),
        step: Vec3::new(0.5, 0.0, 0.0),
        size: [0.6, 0.6],
        even: [0.9, 0.9, 0.9, 0.8],
        odd: [0.7, 0.8, 0.9, 0.8],
        renderer: "blend: PremultipliedAlpha, lighting: Lit, facing: Camera, sort: ViewDepth"
            .into(),
        ..Sprites::default()
    };
    let effect = sprites.add(&mut scene, &material, "clustered");
    play(&mut scene, &effect, Vec3::ZERO, 0);
    render_after(r, &mut scene, 1)
}

/// Golden of [`lit_particles_receive_clustered_lights`]'s scene. Blessed on Metal (the M3
/// Pro).
#[test]
fn lit_particles_receive_clustered_lights_golden() {
    let Some(mut r) = renderer() else { return };
    let image = clustered_scene(&mut r);
    common::golden_in("m11_sparx", "sprite_lit_clustered", &image);
}

/// The real frame binds Photon's global distance field to `scene_sdf`: a world-space sprite
/// falling through `collide_sdf` rests on the floor under Photon; with GI off there is no field,
/// so the emitter is left out (reported, nothing drawn) and the frame still renders.
#[test]
fn real_frame_binds_the_sdf_clipmap() {
    let Some(mut r) = renderer() else { return };
    let mut visible = |technique: concordia_render::gi::GiTechnique| {
        r.set_gi(concordia_render::gi::Gi {
            technique,
            ..Default::default()
        })
        .unwrap();
        let mut scene = scene_from(Vec3::new(0.0, 2.0, 6.0));
        let floor = scene.material("floor", unlit([0.05, 0.05, 0.05, 1.0]));
        scene.mesh(
            "cube",
            floor,
            Vec3::new(0.0, -0.5, 0.0),
            Quat::IDENTITY,
            Vec3::new(10.0, 1.0, 10.0),
        );
        let material = white(&mut scene);
        let sprites = Sprites {
            start: Vec3::new(0.0, 2.0, 0.0),
            size: [0.5, 0.5],
            sim_space: "World",
            update_more: r#", (module: "builtin:vfx-module/gravity"), (module: "builtin:vfx-module/collide_sdf", args: { "restitution": Lit(F32(0.0)) })"#.into(),
            ..Sprites::default()
        };
        let effect = sprites.add(&mut scene, &material, &format!("sdf_{technique:?}"));
        play(&mut scene, &effect, Vec3::ZERO, 0);
        bright(&run_frames(&mut r, &mut scene, 90, |_, _| {}))
    };
    let photon = visible(concordia_render::gi::GiTechnique::photon);
    let off = visible(concordia_render::gi::GiTechnique::off);
    eprintln!("scene_sdf: {photon} bright pixels under Photon, {off} with GI off");
    assert!(
        photon > 40,
        "the sprite rests on the floor through the field: {photon}"
    );
    assert_eq!(off, 0, "without the field the emitter is left out");
}

/// Mesh particles draw with one `DrawIndexedIndirect` per instance over the mesh's indices, one
/// instance per particle: five cubes cost one draw call more than the scene without them, each
/// cube shows where its particle is, and the size attribute scales it.
#[test]
fn mesh_particles_draw_indexed_indirect() {
    let Some(mut r) = renderer() else { return };
    let mut scene = scene_from(Vec3::new(0.0, 0.0, 6.0));
    let floor = scene.material("floor", unlit([0.1, 0.1, 0.1, 1.0]));
    scene.mesh(
        "cube",
        floor,
        Vec3::new(0.0, -2.0, 0.0),
        Quat::IDENTITY,
        Vec3::new(8.0, 0.2, 8.0),
    );
    let before = scene.render(&mut r, SIZE, SIZE);
    let base_calls = r.stats().draw_calls;
    let material = white(&mut scene);
    let sprites = Sprites {
        count: 5,
        start: Vec3::new(-2.0, 0.0, 0.0),
        step: Vec3::new(1.0, 0.0, 0.0),
        size: [0.5, 0.5],
        raw_renderer: Some(
            r#"Mesh(mesh: "builtin:mesh/cube", material: Some("{material}"), lighting: Unlit, orient: None, sort: None)"#.into(),
        ),
        ..Sprites::default()
    };
    let effect = sprites.add(&mut scene, &material, "cubes");
    play(&mut scene, &effect, Vec3::ZERO, 0);
    let image = render_after(&mut r, &mut scene, 1);
    assert_eq!(
        r.stats().draw_calls,
        base_calls + 1,
        "one draw for five mesh particles"
    );
    for id in 0..5 {
        let [x, y] = project(Vec3::new(0.0, 0.0, 6.0), sprites.position(id, 1));
        let p = pixel(&image, x as u32, y as u32);
        assert!(
            p[0] > 240 && p[1] > 240,
            "particle {id} at ({x}, {y}) shows its white cube: {p:?}"
        );
    }
    // A 0.5 m cube at 6 m is about 12 px wide: half a cube off its centre is still the floor's.
    let [x, y] = project(
        Vec3::new(0.0, 0.0, 6.0),
        sprites.position(0, 1) + Vec3::new(0.0, 0.5, 0.0),
    );
    assert!(
        pixel(&image, x as u32, y as u32)[0] < 50,
        "the size scales the cube"
    );
    assert_ne!(before.rgba, image.rgba);
}

/// M21 21.75: a mesh particle blends as its renderer says (Niagara's Mesh Renderer with a
/// translucent material): a half-covering orange cube over a blue wall shows, in linear light,
/// the premultiplied blend `c·a + (1 − a)·wall`, the additive sum `wall + c·a`, and an opaque
/// (`AlphaClip`) cube its own colour.
#[test]
fn blended_mesh_particles_blend_as_their_renderer_says() {
    let Some(mut r) = renderer() else { return };
    let eye = Vec3::new(0.0, 0.0, 6.0);
    let tint = [1.0f32, 0.5, 0.0, 0.5];
    let wall = [0.1f32, 0.2, 0.6];
    for blend in ["PremultipliedAlpha", "Additive", "AlphaClip"] {
        let mut scene = scene_from(eye);
        let backdrop = scene.material("wall", unlit([wall[0], wall[1], wall[2], 1.0]));
        scene.mesh(
            "cube",
            backdrop,
            Vec3::new(0.0, 0.0, -3.0),
            Quat::IDENTITY,
            Vec3::new(20.0, 20.0, 0.2),
        );
        let material = white(&mut scene);
        let sprites = Sprites {
            even: tint,
            raw_renderer: Some(format!(
                r#"Mesh(mesh: "builtin:mesh/cube", material: Some("{{material}}"), lighting: Unlit, orient: None, sort: None, blend: {blend})"#
            )),
            ..Sprites::default()
        };
        let effect = sprites.add(&mut scene, &material, "cube");
        play(&mut scene, &effect, Vec3::ZERO, 0);
        let image = render_after(&mut r, &mut scene, 1);
        let p = pixel(&image, SIZE / 2, SIZE / 2);
        let got = [linear(p[0]), linear(p[1]), linear(p[2])];
        let a = tint[3];
        let want: [f32; 3] = std::array::from_fn(|i| match blend {
            "PremultipliedAlpha" => tint[i] * a + (1.0 - a) * wall[i],
            "Additive" => wall[i] + tint[i] * a,
            _ => tint[i],
        });
        eprintln!("{blend}: got {got:?}, want {want:?}");
        for i in 0..3 {
            assert!(
                (got[i] - want[i]).abs() < 0.02,
                "{blend}: channel {i} is {}, want {} ({got:?})",
                got[i],
                want[i]
            );
        }
    }
}

/// M21 21.47: a mesh particle's pose (its own turn and per-axis scale) and camera facing place it
/// where the CPU mirror (`mesh_vertex`) says: a bar 2 × 0.25 × 0.25 turned 90° about Z stands
/// upright; facing the camera, it lies along the camera's right whatever the view.
#[test]
fn mesh_particles_take_their_pose_and_face_the_camera() {
    let Some(mut r) = renderer() else { return };
    let quarter = std::f32::consts::FRAC_1_SQRT_2;
    for (eye, orient, rotation) in [
        (
            Vec3::new(0.0, 0.0, 6.0),
            "None",
            [0.0, 0.0, quarter, quarter],
        ),
        (Vec3::new(3.0, 2.0, 5.0), "Camera", [0.0, 0.0, 0.0, 1.0]),
    ] {
        let mut scene = scene_from(eye);
        let material = white(&mut scene);
        let sprites = Sprites {
            size: [1.0, 1.0],
            raw_renderer: Some(format!(
                r#"Mesh(mesh: "builtin:mesh/cube", material: Some("{{material}}"), lighting: Unlit, orient: {orient}, sort: None, rotation: ({}, {}, {}, {}), scale: (2.0, 0.25, 0.25))"#,
                rotation[0], rotation[1], rotation[2], rotation[3]
            )),
            ..Sprites::default()
        };
        let effect = sprites.add(&mut scene, &material, "bar");
        play(&mut scene, &effect, Vec3::ZERO, 0);
        let image = render_after(&mut r, &mut scene, 1);
        let [right, up] = camera_axes(eye);
        let camera = [right, up, right.cross(up)];
        let orient = match orient {
            "Camera" => concordia_sparx::format::Orient::Camera,
            _ => concordia_sparx::format::Orient::None,
        };
        let pose = MeshPose::new(rotation, [2.0, 0.25, 0.25], [0.0, 1.0, 0.0]);
        let center = sprites.position(0, 1);
        let at = |v: Vec3| {
            let w = mesh_vertex((center, 1.0, 0.0), (orient, pose), Vec3::ZERO, camera, v);
            let [x, y] = project(eye, w);
            pixel(&image, x as u32, y as u32)
        };
        // Along the bar's length (its local X), near both ends: white.
        for x in [-0.4, 0.4] {
            let p = at(Vec3::new(x, 0.0, 0.5));
            assert!(p[0] > 200, "{orient:?}: the bar reaches local x {x}: {p:?}");
        }
        // Across it, where an unscaled cube would still be: not drawn.
        let w = mesh_vertex(
            (center, 1.0, 0.0),
            (orient, pose),
            Vec3::ZERO,
            camera,
            Vec3::ZERO,
        );
        let side = match orient {
            concordia_sparx::format::Orient::Camera => up,
            _ => Vec3::X,
        };
        let [x, y] = project(eye, w + side * 0.4);
        let p = pixel(&image, x as u32, y as u32);
        assert!(p[0] < 50, "{orient:?}: the bar is thin across: {p:?}");
    }
}

/// M21 21.47: an effect's emitters draw in their renderers' sort order (Niagara's Sort Order
/// Hint): of two overlapping sprites, the higher order shows on top whichever is nearer.
#[test]
fn an_effects_emitters_draw_in_their_sort_order() {
    let Some(mut r) = renderer() else { return };
    let eye = Vec3::new(0.0, 0.0, 6.0);
    for (near_order, far_order, want_red) in [(1, 0, true), (0, 1, false)] {
        let mut scene = scene_from(eye);
        let material = white(&mut scene);
        let near = Sprites {
            start: Vec3::new(0.0, 0.0, 1.0),
            size: [1.5, 1.5],
            even: [1.0, 0.0, 0.0, 1.0],
            renderer: format!(
                "blend: PremultipliedAlpha, lighting: Unlit, facing: Camera, sort: None, \
                 sort_order: {near_order}"
            ),
            ..Sprites::default()
        };
        let effect = near.add_edited(&mut scene, &material, "ordered", |text| {
            let open = text.find("\"e\": ").unwrap() + 5;
            let close = text.rfind(" })").unwrap();
            let body = &text[open..close];
            let far = body
                .replace("Float3((0.0, 0.0, 1.0))", "Float3((0.0, 0.0, -1.0))")
                .replace(
                    "Float4((1.0, 0.0, 0.0, 1.0))",
                    "Float4((0.0, 1.0, 0.0, 1.0))",
                )
                .replace(
                    &format!("sort_order: {near_order}"),
                    &format!("sort_order: {far_order}"),
                );
            format!("{} \"a\": {body}, \"b\": {far} }})", &text[..open - 5])
        });
        play(&mut scene, &effect, Vec3::ZERO, 0);
        let image = render_after(&mut r, &mut scene, 1);
        let p = pixel(&image, SIZE / 2, SIZE / 2);
        match want_red {
            true => assert!(p[0] > 200 && p[1] < 50, "the near sprite on top: {p:?}"),
            false => assert!(p[1] > 200 && p[0] < 50, "the far sprite on top: {p:?}"),
        }
    }
}

/// An unlit white slab whose colour and alpha are the instance's custom data.
const CUSTOM_COLOURED: &str = r#"(
    nodes: { "surface": Slab((base_color: (1.0, 1.0, 1.0, 1.0))) },
    root: "surface",
    unlit: true,
    shader: (
        nodes: { "k": (op: "input.instance_custom") },
        drives: { "surface.base_color": Link("k", "out") },
    ),
)"#;

/// M21 21.47: a particle material's graph runs on sprites and mesh particles, and its instance
/// custom data is the particle's dynamic parameter (Niagara's Dynamic Material Parameters).
#[test]
fn particle_materials_read_the_dynamic_parameter_as_custom_data() {
    let Some(mut r) = renderer() else { return };
    let eye = Vec3::new(0.0, 0.0, 6.0);
    let mesh = r#"Mesh(mesh: "builtin:mesh/cube", material: Some("{material}"), lighting: Unlit, orient: None, sort: None)"#;
    for (raw, value) in [
        (None, [0.0, 1.0, 0.0, 1.0]),
        (None, [1.0, 0.0, 0.0, 1.0]),
        (Some(mesh.to_owned()), [0.0, 0.0, 1.0, 1.0]),
    ] {
        let mut scene = scene_from(eye);
        let material = scene.material(
            "custom",
            concordia_assets::read_material(CUSTOM_COLOURED).unwrap(),
        );
        let sprites = Sprites {
            size: [1.5, 1.5],
            update_more: format!(
                r#"(module: "builtin:vfx-module/dynamic_parameter", args: {{ "value": Lit(Float4(({:?}, {:?}, {:?}, {:?}))) }})"#,
                value[0], value[1], value[2], value[3]
            ),
            raw_renderer: raw,
            ..Sprites::default()
        };
        let effect = sprites.add_edited(&mut scene, &material, "custom", |t| {
            t.replacen(
                "spawn_stack: [",
                r#"attributes: { "dynamic_param": Float4 }, spawn_stack: ["#,
                1,
            )
        });
        play(&mut scene, &effect, Vec3::ZERO, 0);
        let image = render_after(&mut r, &mut scene, 2);
        let p = pixel(&image, SIZE / 2, SIZE / 2);
        for c in 0..3 {
            let want = value[c] > 0.5;
            assert_eq!(p[c] > 200, want, "channel {c} of {value:?}: {p:?}");
            assert_eq!(p[c] < 50, !want, "channel {c} of {value:?}: {p:?}");
        }
    }
}

/// A two-closure material on particles is fitted to their closure budget of 1 by ADR-0068's
/// deterministic rule (mix merged by parameter blending), reported (and logged once): the sprite
/// draws exactly as with the fitted material given directly.
#[test]
fn multi_closure_material_is_downgraded_with_a_warning() {
    use concordia_assets::{Material, MaterialNode, Slab};
    let Some(mut r) = renderer() else { return };
    let slab = |c: [f32; 3]| {
        MaterialNode::Slab(Slab {
            base_color: [c[0], c[1], c[2], 1.0],
            roughness: 1.0,
            metallic: 0.0,
            ..Slab::default()
        })
    };
    let two = Material {
        nodes: [
            ("red".to_owned(), slab([0.9, 0.1, 0.1])),
            ("blue".to_owned(), slab([0.1, 0.1, 0.9])),
            (
                "mix".to_owned(),
                MaterialNode::Horizontal {
                    a: "red".into(),
                    b: "blue".into(),
                    mix: 0.25,
                    mix_texture: None,
                    mix_uv: Default::default(),
                },
            ),
        ]
        .into(),
        root: "mix".to_owned(),
        unlit: true,
        ..Material::default()
    };
    let budget = concordia_material::ClosureBudget::new(1).unwrap();
    let (fitted, _) = concordia_material::fit_budget(&two, budget).unwrap();
    let draw = |r: &mut Renderer, material: Material, name: &str| {
        let mut scene = scene_from(Vec3::new(0.0, 0.0, 4.0));
        let m = scene.material(name, material);
        let effect = Sprites {
            size: [1.5, 1.5],
            ..Sprites::default()
        }
        .add(&mut scene, &m, name);
        play(&mut scene, &effect, Vec3::ZERO, 0);
        render_after(r, &mut scene, 1)
    };
    let downgraded = draw(&mut r, two, "two");
    let reports = r.particle_material_reports();
    assert_eq!(reports.len(), 1, "{reports:?}");
    assert_eq!((reports[0].1.before, reports[0].1.after), (2, 1));
    let direct = draw(&mut r, fitted, "fitted");
    assert!(r.particle_material_reports().is_empty());
    assert_eq!(
        downgraded.rgba, direct.rgba,
        "the downgrade is ADR-0068's rule"
    );
    let p = pixel(&downgraded, SIZE / 2, SIZE / 2);
    assert!(p[0] > p[2], "a quarter blue over red: {p:?}");
}

/// Two overlapping sprites over an opaque cube: `vfx_overdraw` counts the particles alone (two
/// steps where both cover, none on the cube alone), and `overdraw` counts particles with surfaces.
#[test]
fn vfx_overdraw_counts_particles_only() {
    let Some(mut r) = renderer() else { return };
    let mut scene = scene_from(Vec3::new(0.0, 0.0, 6.0));
    let grey = scene.material("grey", unlit([0.5, 0.5, 0.5, 1.0]));
    scene.mesh(
        "cube",
        grey,
        Vec3::new(0.0, 0.0, -2.0),
        Quat::IDENTITY,
        Vec3::new(6.0, 6.0, 0.2),
    );
    let material = white(&mut scene);
    let sprites = Sprites {
        count: 2,
        start: Vec3::new(-0.3, 0.0, 0.0),
        step: Vec3::new(0.6, 0.0, 0.0),
        size: [1.0, 1.0],
        ..Sprites::default()
    };
    let effect = sprites.add(&mut scene, &material, "pair");
    play(&mut scene, &effect, Vec3::ZERO, 0);
    steps(&mut r, 1, 1);
    let vfx = scene.render_mode(&mut r, SIZE, SIZE, concordia_render::ViewMode::vfx_overdraw);
    let all = scene.render_mode(&mut r, SIZE, SIZE, concordia_render::ViewMode::overdraw);
    let red = |image: &Image, x: u32, y: u32| linear(pixel(image, x, y)[0]);
    let (both, wall) = ((SIZE / 2, SIZE / 2), (SIZE / 2, 8));
    assert!(
        (red(&vfx, both.0, both.1) - 0.24).abs() < 0.01,
        "two particles: {}",
        red(&vfx, both.0, both.1)
    );
    assert!(
        red(&vfx, wall.0, wall.1) < 0.005,
        "the wall adds nothing: {}",
        red(&vfx, wall.0, wall.1)
    );
    // `overdraw` counts every surface layer (the wall cube's two faces) and the two particles.
    let (layers, wall_only) = (red(&all, both.0, both.1), red(&all, wall.0, wall.1));
    assert!(wall_only > 0.1, "the wall counts: {wall_only}");
    assert!(
        (layers - wall_only - 0.24).abs() < 0.01,
        "two particles over the wall: {layers} vs {wall_only}"
    );
}

/// Golden of the particles' overdraw view. Blessed on Metal (the M3 Pro).
#[test]
fn vfx_overdraw_view_mode_golden() {
    let Some(mut r) = renderer() else { return };
    let mut scene = scene_from(Vec3::new(0.0, 0.5, 5.0));
    let material = white(&mut scene);
    let sprites = Sprites {
        count: 16,
        start: Vec3::new(-1.5, -0.5, -1.5),
        step: Vec3::new(0.2, 0.06, 0.2),
        size: [0.9, 0.9],
        ..Sprites::default()
    };
    let effect = sprites.add(&mut scene, &material, "layers");
    play(&mut scene, &effect, Vec3::ZERO, 0);
    steps(&mut r, 1, 1);
    let image = scene.render_mode(&mut r, SIZE, SIZE, concordia_render::ViewMode::vfx_overdraw);
    common::golden_in("m11_sparx", "vfx_overdraw", &image);
}

/// A 2 × 2 texture: black left column, white right column.
fn two_texels() -> TextureData {
    let (k, w) = ([0u8, 0, 0, 255], [255u8, 255, 255, 255]);
    TextureData {
        width: 2,
        height: 2,
        format: TextureFormat::Rgba8Srgb,
        mips: vec![[k, w, k, w].concat()],
    }
}

/// A sprite's texture is filtered (M11 post-close fix, the blocky smoke): a 2 × 2 texture
/// stretched over a sprite ramps smoothly from the black texel's centre to the white one's along
/// the middle row (bilinear), rather than stepping once at the middle (point sampling).
#[test]
fn sprite_textures_are_filtered_between_texels() {
    let Some(mut r) = renderer() else { return };
    let eye = Vec3::new(0.0, 0.0, 4.0);
    let mut scene = scene_from(eye);
    let texture = scene.assets.insert_texture("two_texels", two_texels());
    let material = scene.material(
        "two_texels",
        common::M1 {
            base_color_texture: Some(texture),
            ..unlit([1.0; 4])
        },
    );
    let sprites = Sprites {
        size: [2.0, 2.0],
        ..Sprites::default()
    };
    let effect = sprites.add(&mut scene, &material, "two_texels");
    play(&mut scene, &effect, Vec3::ZERO, 0);
    let image = render_after(&mut r, &mut scene, 1);
    // The texel centres (u = 1/4 and 3/4) in pixels along the middle row.
    let [left, right] = [-0.5f32, 0.5].map(|x| project(eye, Vec3::new(x, 0.0, 0.0))[0]);
    let y = SIZE / 2;
    let row: Vec<f32> = (left.ceil() as u32 + 1..right.floor() as u32 - 1)
        .map(|x| luma(&image, x, y))
        .collect();
    let between = row.iter().filter(|v| **v > 0.05 && **v < 0.95).count();
    assert!(
        between * 10 >= row.len() * 8,
        "{between} of {} pixels between the texels are in between black and white: {row:?}",
        row.len()
    );
    for (i, pair) in row.windows(2).enumerate() {
        assert!(
            pair[1] >= pair[0] - 0.01,
            "the ramp turns back at {i}: {row:?}"
        );
    }
    // Halfway between the centres (u = 1/2) is half grey.
    let mid = luma(&image, SIZE / 2, y);
    assert!((mid - 0.5).abs() < 0.06, "half grey at the middle: {mid}");
}

/// A camera at `ev100`, otherwise `camera()`'s.
fn camera_at(ev100: f32) -> Camera {
    Camera {
        exposure_ev100: ev100,
        ..camera()
    }
}

/// The mean linear luminance of the centre 8 × 8 pixels of `material`'s sprite (additive,
/// `lighting`) seen by a camera at `ev100`.
fn particle_at(
    r: &mut Renderer,
    material: impl Into<concordia_assets::Material>,
    lighting: &str,
    ev100: f32,
) -> f32 {
    let mut scene = Scene::new();
    scene.camera(Vec3::new(0.0, 0.0, 4.0), Vec3::ZERO, camera_at(ev100));
    let material = scene.material("glow", material);
    let sprites = Sprites {
        size: [1.5, 1.5],
        renderer: format!("blend: Additive, lighting: {lighting}, facing: Camera, sort: None"),
        ..Sprites::default()
    };
    let effect = sprites.add(&mut scene, &material, "glow");
    play(
        &mut scene,
        &effect,
        Vec3::ZERO,
        common::sparx::fresh_generation(),
    );
    let image = render_after(r, &mut scene, 1);
    let c = SIZE / 2;
    mean_luma(&image, c - 4..c + 4, c - 4..c + 4)
}

/// The exposure at 1 (EV100 log2(1/1.2)) and one stop darker.
const EV_ONE: f32 = -0.263_034_4;

/// Sparx particles are scene-referred (ADR-0102's 2026-12-01 amendment): the camera's exposure
/// scales an unlit additive particle (its albedo plus emission) and a lit one's emission alike,
/// one stop halving them, two stops quartering them, within 2 % (8-bit sRGB quantization;
/// measured 0.65 % and 0.44 % on the RTX 3090).
#[test]
fn exposure_scales_unlit_and_lit_particles() {
    let Some(mut r) = renderer() else { return };
    let unlit_glow = common::M1 {
        emissive: [0.3; 3],
        alpha_mode: AlphaMode::Blend,
        ..unlit([0.3, 0.3, 0.3, 1.0])
    };
    let lit_glow = common::M1 {
        base_color: [0.0, 0.0, 0.0, 1.0],
        metallic: 0.0,
        emissive: [0.6; 3],
        alpha_mode: AlphaMode::Blend,
        ..common::M1::default()
    };
    for (name, material, lighting) in [("unlit", unlit_glow, "Unlit"), ("lit", lit_glow, "Lit")] {
        let base = particle_at(&mut r, material.clone(), lighting, EV_ONE);
        assert!((base - 0.6).abs() < 0.03, "{name}: {base} at exposure 1");
        for stops in [1.0f32, 2.0] {
            let darker = particle_at(&mut r, material.clone(), lighting, EV_ONE + stops);
            let ratio = darker / base;
            let want = 2f32.powf(-stops);
            println!("{name}: {stops} stops: {base} → {darker}, ratio {ratio} (want {want})");
            assert!(
                (ratio / want - 1.0).abs() < 0.02,
                "{name}: {stops} stops scaled by {ratio}, want {want} ({base} → {darker})"
            );
        }
    }
}

/// Forward's unlit surfaces stay screen-referred (ADR-0102 #2, unchanged for surfaces): an
/// opaque unlit box renders byte for byte the same at any exposure.
#[test]
fn forward_unlit_surfaces_ignore_exposure() {
    let Some(mut r) = renderer() else { return };
    let render = |r: &mut Renderer, ev100: f32| {
        let mut scene = Scene::new();
        scene.camera(Vec3::new(0.0, 0.0, 4.0), Vec3::ZERO, camera_at(ev100));
        let material = scene.material(
            "flat",
            common::M1 {
                emissive: [0.3; 3],
                ..unlit([0.3, 0.3, 0.3, 1.0])
            },
        );
        scene.mesh("cube", material, Vec3::ZERO, Quat::IDENTITY, Vec3::ONE);
        scene.render(r, SIZE, SIZE)
    };
    let base = render(&mut r, EV_ONE);
    let c = pixel(&base, SIZE / 2, SIZE / 2);
    assert!(c[0] > 150, "the box is drawn: {c:?}");
    for stops in [1.0, 6.0] {
        assert!(
            render(&mut r, EV_ONE + stops).rgba == base.rgba,
            "{stops} stops changed an unlit surface"
        );
    }
}

/// M21 21.112 (ADR-0547): the vertex stage reads `size` and `color` only when a module writes
/// them; read as zeroed only (`collide_plane`'s `size`), they are absent, so a mesh particle keeps
/// size 1 and a sprite its fallback size instead of collapsing to zero.
#[test]
fn unwritten_size_and_color_are_not_drawn_from_the_pool() {
    use concordia_render::sparx::draw::{NO_ATTRIBUTE, SpriteRow};
    use concordia_sparx::layout::{AttributeLayout, AttributeUse};
    let names = |n: &[&str]| n.iter().map(|s| (*s).to_owned()).collect();
    let zeroed = AttributeUse {
        reads: names(&["position", "size", "color"]),
        writes: names(&["position"]),
        defaults: names(&["size", "color"]),
    };
    let layout =
        AttributeLayout::new(8, &Default::default(), std::slice::from_ref(&zeroed)).unwrap();
    let words = SpriteRow::attribute_words(&layout, "size", "color");
    assert!(layout.region("size").is_some() && layout.region("color").is_some());
    assert_eq!((words[2], words[3]), (NO_ATTRIBUTE, NO_ATTRIBUTE));
    let sized = AttributeUse {
        writes: names(&["size", "color"]),
        ..Default::default()
    };
    let layout = AttributeLayout::new(8, &Default::default(), &[zeroed, sized]).unwrap();
    let words = SpriteRow::attribute_words(&layout, "size", "color");
    assert_eq!(
        (words[2], words[3]),
        (
            SpriteRow::attribute_word(&layout, "size"),
            SpriteRow::attribute_word(&layout, "color")
        )
    );
    assert_ne!(words[2], NO_ATTRIBUTE);
}
