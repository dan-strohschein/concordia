//! Sparx's ribbons in the frame (M11 11.9): a comet trail behind a moving entity, drawn through
//! `sparx.sort`'s ribbon passes and `DrawIndirect` inside the translucent pass.

mod common;

use common::sparx::{linear, play, steps};
use common::{Scene, pixel, renderer, unlit};
use concordia_assets::AssetRef;
use concordia_core::math::{Mat4, Quat, Vec3, Vec4};
use concordia_render::{Camera, Image, Msaa, Projection, Renderer, Tonemap};

const SIZE: u32 = 128;

fn camera() -> Camera {
    Camera {
        projection: Projection::Perspective {
            fov_y: 0.8,
            near: 0.1,
            far: 100.0,
        },
        msaa: Msaa::Off,
        exposure_ev100: (1.0f32 / 1.2).log2(),
        tonemap: Tonemap::Linear,
        clear: [0.0, 0.0, 0.0, 1.0],
        ..Camera::default()
    }
}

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

/// A comet trail: points every `1 / per_metre` m behind a `World` entity, living `life` seconds,
/// widths from `size_over_life` (`start` to `end`), colors from `color_over_life`, drawn by
/// `ribbon` (its fields after `material`).
fn trail(
    per_metre: f32,
    life: f32,
    widths: [f32; 2],
    colors: [[f32; 4]; 2],
    ribbon: &str,
) -> String {
    format!(
        r#"Effect(version: 1, emitters: {{ "trail": (capacity: 256, sim_space: World,
            bounds: (min: (-20.0, -20.0, -20.0), max: (20.0, 20.0, 20.0)),
            spawn: [PerDistance(per_metre: Lit(F32({per_metre:?})))],
            spawn_stack: [
                (module: "builtin:vfx-module/spawn_point"),
                (module: "builtin:vfx-module/init_lifetime", args: {{ "shortest": Lit(F32({life:?})), "longest": Lit(F32({life:?})) }}),
            ],
            update_stack: [
                (module: "builtin:vfx-module/size_over_life", args: {{ "start": Lit(Float2(({:?}, {:?}))), "end": Lit(Float2(({:?}, {:?}))) }}),
                (module: "builtin:vfx-module/color_over_life", args: {{ "start": Lit(Float4(({:?}, {:?}, {:?}, {:?}))), "end": Lit(Float4(({:?}, {:?}, {:?}, {:?}))) }}),
                (module: "builtin:vfx-module/kill_by_age"),
            ],
            renderers: [Ribbon(material: "{{material}}", {ribbon})]) }})"#,
        widths[0],
        widths[0],
        widths[1],
        widths[1],
        colors[0][0],
        colors[0][1],
        colors[0][2],
        colors[0][3],
        colors[1][0],
        colors[1][1],
        colors[1][2],
        colors[1][3],
    )
}

fn add(scene: &mut Scene, text: &str, material: &AssetRef, name: &str) -> AssetRef {
    let text = text.replace("{material}", &material.to_string());
    let effect = concordia_sparx::read_effect(&text).unwrap_or_else(|e| panic!("{e:#?}\n{text}"));
    scene.assets.insert_effect(name, effect)
}

/// Moves `entity` along `path(frame)` for `frames` frames of one step each; the last image.
fn fly(
    r: &mut Renderer,
    scene: &mut Scene,
    entity: concordia_core::id::EntityId,
    frames: u64,
    path: impl Fn(u64) -> Vec3,
) -> Image {
    let mut image = None;
    for f in 1..=frames {
        let t = concordia_scene::builtin::Transform {
            translation: path(f),
            rotation: Quat::IDENTITY,
            scale: Vec3::ONE,
        };
        scene.world.insert(entity, t).unwrap();
        steps(r, f, 1);
        image = Some(scene.render(r, SIZE, SIZE));
    }
    image.unwrap()
}

fn luma(image: &Image, x: u32, y: u32) -> f32 {
    let p = pixel(image, x, y);
    (linear(p[0]) + linear(p[1]) + linear(p[2])) / 3.0
}

/// The comet trail (the gate's scene, in miniature): an entity flying along x leaves a ribbon
/// behind it from where it started to where it is, unbroken along the path and nowhere else.
#[test]
fn comet_trail_follows_its_entity() {
    let Some(mut r) = renderer() else { return };
    let eye = Vec3::new(0.0, 0.0, 6.0);
    let mut scene = Scene::new();
    scene.camera(eye, Vec3::ZERO, camera());
    let material = scene.material("white", unlit([1.0; 4]));
    let text = trail(
        20.0,
        10.0,
        [0.3, 0.3],
        [[1.0; 4], [1.0; 4]],
        "blend: PremultipliedAlpha, lighting: Unlit, uv: Stretch, facing: Camera, max_segments: 256, max_gap: 0.5",
    );
    let effect = add(&mut scene, &text, &material, "comet");
    let entity = play(&mut scene, &effect, Vec3::new(-2.0, 0.0, 0.0), 0);
    // 0.05 m a frame from x = -2 to x = 1.
    let image = fly(&mut r, &mut scene, entity, 60, |f| {
        Vec3::new(-2.0 + 0.05 * (f - 1) as f32, 0.0, 0.0)
    });
    let y = SIZE / 2;
    let (from, to) = (
        project(eye, Vec3::new(-2.0, 0.0, 0.0))[0],
        project(eye, Vec3::new(0.95, 0.0, 0.0))[0],
    );
    let lit: Vec<u32> = (0..SIZE).filter(|&x| luma(&image, x, y) > 0.5).collect();
    eprintln!(
        "trail: lit x {:?}..{:?} on the path, expected {from}..{to}",
        lit.first(),
        lit.last()
    );
    for x in (from.ceil() as u32 + 1)..(to.floor() as u32).saturating_sub(1) {
        assert!(luma(&image, x, y) > 0.5, "the trail is unbroken at x {x}");
    }
    assert!(
        (lit[0] as f32 - from).abs() < 2.0 && (*lit.last().unwrap() as f32 - to).abs() < 2.0,
        "the trail runs from the start to the entity: {:?}..{:?}",
        lit.first(),
        lit.last()
    );
    // Above and below the 0.3 m strip: nothing.
    for x in (0..SIZE).step_by(4) {
        for dy in [12u32, 20] {
            assert!(
                luma(&image, x, y - dy) < 0.02 && luma(&image, x, y + dy) < 0.02,
                "({x}, ±{dy})"
            );
        }
    }
}

/// Lit ribbons shade as lit sprites do (11.8.2's path, V6): a lit trail near a point light at its
/// left end is much brighter there than at its far end; the same unlit trail is even.
#[test]
fn lit_ribbons_receive_clustered_lights() {
    let Some(mut r) = renderer() else { return };
    let eye = Vec3::new(0.0, 0.0, 6.0);
    let mut lit_trail = |lighting: &str| {
        let mut scene = Scene::new();
        scene.camera(eye, Vec3::ZERO, camera());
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
        let material = scene.material(
            "matte",
            common::M1 {
                metallic: 0.0,
                roughness: 1.0,
                ..common::M1::default()
            },
        );
        let text = trail(
            20.0,
            10.0,
            [0.5, 0.5],
            [[0.9, 0.9, 0.9, 0.9]; 2],
            &format!(
                "blend: PremultipliedAlpha, lighting: {lighting}, uv: Stretch, facing: Camera, max_segments: 256, max_gap: 0.5"
            ),
        );
        let effect = add(&mut scene, &text, &material, &format!("lit_{lighting}"));
        let entity = play(&mut scene, &effect, Vec3::new(-2.0, 0.0, 0.0), 0);
        let image = fly(&mut r, &mut scene, entity, 80, |f| {
            Vec3::new(-2.0 + 0.05 * (f - 1) as f32, 0.0, 0.0)
        });
        let mean = |xs: std::ops::Range<u32>| {
            let n = (xs.len() * 9) as f32;
            xs.flat_map(|x| (60..69).map(move |y| (x, y)))
                .map(|(x, y)| luma(&image, x, y))
                .sum::<f32>()
                / n
        };
        let (near, far) = (
            mean(
                project(eye, Vec3::new(-1.8, 0.0, 0.0))[0] as u32
                    ..project(eye, Vec3::new(-1.4, 0.0, 0.0))[0] as u32,
            ),
            mean(
                project(eye, Vec3::new(1.4, 0.0, 0.0))[0] as u32
                    ..project(eye, Vec3::new(1.8, 0.0, 0.0))[0] as u32,
            ),
        );
        eprintln!("{lighting} ribbon: {near} near the light, {far} far");
        (near, far)
    };
    let (near, far) = lit_trail("Lit");
    assert!(
        near > 0.05 && near > 4.0 * far,
        "lit: near {near}, far {far}"
    );
    let (a, b) = lit_trail("Unlit");
    assert!((a - b).abs() < 0.05 * a.max(b), "unlit: {a} and {b}");
}

/// Goldens of the ribbon renderer: a tapering camera-facing trail with stretched u, an additive
/// tiled trail, and an axis-facing ribbon along a curve. Blessed on Metal only (pre-release
/// testing); run with `--ignored`.
#[test]
#[ignore = "goldens blessed on Metal only: plans/README.md, pre-release testing"]
fn ribbon_goldens() {
    let Some(mut r) = renderer() else { return };
    let eye = Vec3::new(0.0, 1.0, 6.0);
    let mut images = Vec::new();
    for (name, ribbon, widths, colors) in [
        (
            "ribbon_stretch",
            "blend: PremultipliedAlpha, lighting: Unlit, uv: Stretch, facing: Camera, max_segments: 256, max_gap: 0.5",
            [0.05, 0.4],
            [[1.0, 0.9, 0.5, 1.0], [0.8, 0.2, 0.1, 0.0]],
        ),
        (
            "ribbon_tile_additive",
            "blend: Additive, lighting: Unlit, uv: Tile(0.5), facing: Camera, max_segments: 256, max_gap: 0.5",
            [0.3, 0.3],
            [[0.3, 0.6, 1.0, 1.0], [0.1, 0.2, 0.4, 1.0]],
        ),
        (
            "ribbon_axis",
            "blend: PremultipliedAlpha, lighting: Unlit, uv: Stretch, facing: Axis((0.0, 1.0, 0.0)), max_segments: 40, max_gap: 0.5",
            [0.5, 0.5],
            [[0.4, 1.0, 0.4, 0.8], [0.4, 1.0, 0.4, 0.8]],
        ),
    ] {
        let mut scene = Scene::new();
        scene.camera(eye, Vec3::ZERO, camera());
        let material = scene.material("white", unlit([1.0; 4]));
        let effect = add(
            &mut scene,
            &trail(20.0, 1.2, widths, colors, ribbon),
            &material,
            name,
        );
        let entity = play(&mut scene, &effect, Vec3::new(-2.0, 0.0, 0.0), 0);
        let image = fly(&mut r, &mut scene, entity, 60, |f| {
            let t = (f - 1) as f32 / 59.0;
            Vec3::new(-2.0 + 4.0 * t, 0.8 * (t * 6.0).sin(), -1.0 + 2.0 * t)
        });
        images.push((name, image));
    }
    let refs: Vec<(&str, &Image)> = images.iter().map(|(n, i)| (*n, i)).collect();
    common::assert_goldens_in("m11_sparx", &refs);
}

/// Ribbon emitters report through the telemetry ring like sprite emitters (M11 11.11b): a
/// flying trail's counts two frames late equal that frame's readback.
#[test]
fn ribbon_emitters_reach_the_telemetry() {
    let Some(mut r) = renderer() else { return };
    let telemetry = concordia_render::sparx::SparxTelemetry::new();
    r.set_vfx_telemetry(std::sync::Arc::clone(&telemetry));
    let mut scene = Scene::new();
    scene.camera(Vec3::new(0.0, 0.0, 6.0), Vec3::ZERO, camera());
    let material = scene.material("white", unlit([1.0; 4]));
    let text = trail(
        20.0,
        10.0,
        [0.3, 0.3],
        [[1.0; 4], [1.0; 4]],
        "blend: PremultipliedAlpha, lighting: Unlit, uv: Stretch, facing: Camera, max_segments: 256, max_gap: 0.5",
    );
    let effect = add(&mut scene, &text, &material, "comet");
    let entity = play(&mut scene, &effect, Vec3::new(-2.0, 0.0, 0.0), 0);
    let mut read = Vec::new();
    for f in 1..=8u64 {
        let number = r.frames() + 1;
        fly(&mut r, &mut scene, entity, 1, |_| {
            Vec3::new(-2.0 + 0.05 * f as f32, 0.0, 0.0)
        });
        let counters = r.read_sparx_counters().unwrap();
        read.push((number, counters[0].3));
    }
    let latest = concordia_sparx::engine::VfxTelemetry::latest(telemetry.as_ref())
        .expect("counts read back");
    let (_, c) = read
        .iter()
        .find(|(n, _)| *n == latest.counts_frame)
        .expect("the counted frame was rendered");
    let e = &latest.emitters[0];
    assert_eq!(e.emitter, "trail");
    assert_eq!(e.capacity, 256);
    assert!(e.alive > 0, "{e:?}");
    assert_eq!(
        [e.alive, e.spawned, e.killed, e.dropped],
        [c[0], c[2], c[3], c[4]]
    );
    assert_eq!(latest.counts_frame + 2, r.frames(), "two frames late");
}
