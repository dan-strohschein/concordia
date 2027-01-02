//! Fog through the froxel volume (M9 9.8a2): Beer–Lambert transmittance, single scattering from
//! the sun and the clustered lights through their shadows (against the path tracer), stability as
//! the camera moves, and frames without fog left as they were. GPU cases skip without a device
//! unless one is required.

mod common;

use common::{Scene, pixel, renderer, unlit};
use concordia_core::math::{Quat, Vec3};
use concordia_render::fog::FogSettings;
use concordia_render::{Camera, DirectionalLight, Fog, Image, Msaa, Projection, Renderer, Tonemap};

/// The size of every test image.
const SIZE: u32 = 64;
/// Distance from the camera to the back wall.
const WALL: f32 = 12.0;
/// The camera's height.
const EYE_Y: f32 = 1.0;

/// Exposure 1: exposed radiance is radiance, displayed linearly.
fn camera(projection: Projection) -> Camera {
    Camera {
        projection,
        msaa: Msaa::Off,
        exposure_ev100: (1.0f32 / 1.2).log2(),
        tonemap: Tonemap::Linear,
        ..Camera::reference()
    }
}

fn perspective() -> Projection {
    Projection::Perspective {
        fov_y: 0.8,
        near: 0.1,
        far: 100.0,
    }
}

fn ortho() -> Projection {
    Projection::Orthographic {
        height: 4.0,
        near: 0.0,
        far: 100.0,
    }
}

/// A camera at (0, `EYE_Y`, 0) looking along −Z at an unlit wall of `value` `WALL` metres away.
fn wall_scene(value: f32, projection: Projection) -> Scene {
    let mut s = Scene::new();
    let face = s.material("wall", unlit([value, value, value, 1.0]));
    s.mesh(
        "cube",
        face,
        Vec3::new(0.0, 0.0, -WALL - 0.5),
        Quat::IDENTITY,
        Vec3::new(80.0, 80.0, 1.0),
    );
    s.camera(
        Vec3::new(0.0, EYE_Y, 0.0),
        Vec3::new(0.0, EYE_Y, -1.0),
        camera(projection),
    );
    s
}

fn add_fog(s: &mut Scene, fog: Fog) {
    let id = s.world.spawn(&mut s.ids).unwrap();
    s.world.insert(id, fog).unwrap();
}

fn srgb_to_linear(c: u8) -> f32 {
    let c = f32::from(c) / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn linear(image: &Image, x: u32, y: u32) -> Vec3 {
    let p = pixel(image, x, y);
    Vec3::new(
        srgb_to_linear(p[0]),
        srgb_to_linear(p[1]),
        srgb_to_linear(p[2]),
    )
}

/// The ray through pixel (x, y)'s centre from the camera of [`wall_scene`]: origin and direction.
fn pixel_ray(projection: Projection, x: u32, y: u32) -> (Vec3, Vec3) {
    let ndc_x = (x as f32 + 0.5) / SIZE as f32 * 2.0 - 1.0;
    let ndc_y = 1.0 - (y as f32 + 0.5) / SIZE as f32 * 2.0;
    match projection {
        Projection::Perspective { fov_y, .. } => {
            let t = (fov_y / 2.0).tan();
            let d = Vec3::new(ndc_x * t, ndc_y * t, -1.0).normalize();
            (Vec3::new(0.0, EYE_Y, 0.0), d)
        }
        Projection::Orthographic { height, .. } => (
            Vec3::new(ndc_x * height / 2.0, EYE_Y + ndc_y * height / 2.0, 0.0),
            Vec3::NEG_Z,
        ),
    }
}

/// Absorbing fog (albedo 0) in front of an unlit wall: each pixel shows the wall at exp(−τ), τ the
/// optical depth along its ray (homogeneous and height fog; perspective and orthographic), within
/// 1.5% plus one step of the 8-bit image.
#[test]
fn fog_transmittance_matches_beer_lambert() {
    let Some(mut r) = renderer() else {
        return;
    };
    let fogs = [
        Fog {
            density: 0.08,
            albedo: [0.0; 3],
            ..Fog::default()
        },
        Fog {
            density: 0.15,
            albedo: [0.0; 3],
            height_falloff: 0.6,
            base_height: 0.0,
            ..Fog::default()
        },
    ];
    let mut worst = 0.0f32;
    for projection in [perspective(), ortho()] {
        for fog in &fogs {
            let mut s = wall_scene(0.8, projection);
            add_fog(&mut s, fog.clone());
            let image = s.render(&mut r, SIZE, SIZE);
            for y in (2..SIZE).step_by(4) {
                for x in (2..SIZE).step_by(4) {
                    let (from, dir) = pixel_ray(projection, x, y);
                    let reach = WALL / -dir.z;
                    let want = 0.8 * fog.transmittance(from, dir, reach);
                    let code = pixel(&image, x, y)[0];
                    let got = srgb_to_linear(code);
                    // One step of the 8-bit output at this level, on top of 1.5%.
                    let step = srgb_to_linear(code.saturating_add(1)) - got;
                    if want > 0.05 {
                        worst = worst.max((got - want).abs() / want);
                    }
                    assert!(
                        (got - want).abs() <= 0.015 * want + step,
                        "{projection:?} {fog:?} ({x}, {y}): {got} vs 0.8 × exp(−τ) = {want}"
                    );
                }
            }
        }
    }
    eprintln!("Beer–Lambert: worst relative error {worst} where the wall shows above 0.05");
}

/// The fog scene for single scattering: black walls (unlit, reflecting nothing) behind height fog,
/// a sun from behind and above, a plate above the near part of the view shadowing it, and a point
/// light just outside the view to the left (a light inside the view peaks between froxels).
fn scattering_scene() -> Scene {
    let mut s = wall_scene(0.0, perspective());
    let black = s.material("black", unlit([0.0, 0.0, 0.0, 1.0]));
    s.mesh(
        "cube",
        black,
        Vec3::new(0.0, 4.0, -3.0),
        Quat::IDENTITY,
        Vec3::new(30.0, 0.1, 5.0),
    );
    let sun = s.entity(
        Vec3::ZERO,
        Quat::from_rotation_arc(Vec3::NEG_Z, Vec3::new(0.2, -1.0, -0.8).normalize()),
        Vec3::ONE,
    );
    s.world
        .insert(
            sun,
            DirectionalLight {
                illuminance_lux: 6.0,
                shadows: Some(Default::default()),
                ..Default::default()
            },
        )
        .unwrap();
    let lamp = s.entity(Vec3::new(-3.5, 1.2, -5.0), Quat::IDENTITY, Vec3::ONE);
    s.world
        .insert(
            lamp,
            concordia_render::PointLight {
                intensity_lumens: 60.0,
                range: 8.0,
                ..Default::default()
            },
        )
        .unwrap();
    add_fog(
        &mut s,
        Fog {
            density: 0.12,
            albedo: [0.9, 0.85, 0.8],
            anisotropy: 0.3,
            height_falloff: 0.15,
            base_height: 0.0,
            ambient_scale: 1.0,
        },
    );
    s
}

/// The path tracer's image of `s` (CPU, single scattering is all the light there is), 8-bit.
fn traced(s: &mut Scene, spp: u32) -> Image {
    use concordia_pathtrace::{Backend, Settings, View, render, scene_from_world};
    let scene = scene_from_world(&s.world, &mut s.assets, &View::Camera(None)).unwrap();
    let hdr = render(
        &scene,
        &Settings {
            width: SIZE,
            height: SIZE,
            spp,
            seed: 11,
            max_bounces: 2,
            threads: None,
            firefly_cap: None,
            light: concordia_pathtrace::LightPaths::All,
        },
        &Backend::Cpu,
    )
    .unwrap();
    Image {
        width: SIZE,
        height: SIZE,
        rgba: hdr.to_rgba8(Tonemap::Linear),
    }
}

fn mean(image: &Image, rows: std::ops::Range<u32>, cols: std::ops::Range<u32>) -> Vec3 {
    let mut sum = Vec3::ZERO;
    let mut n = 0.0;
    for y in rows {
        for x in cols.clone() {
            sum += linear(image, x, y);
            n += 1.0;
        }
    }
    sum / n
}

/// Each 8 × 8 block's mean within 12% (of the brighter) of the traced `reference`'s.
fn assert_blocks_match(image: &Image, reference: &Image, what: &str) {
    for by in (0..SIZE).step_by(8) {
        for bx in (0..SIZE).step_by(8) {
            let g = mean(image, by..by + 8, bx..bx + 8);
            let w = mean(reference, by..by + 8, bx..bx + 8);
            let scale = g.max_element().max(w.max_element()).max(0.05);
            assert!(
                (g - w).abs().max_element() <= 0.12 * scale,
                "{what}: block ({bx}, {by}): {g} vs traced {w}"
            );
        }
    }
}

/// Fog with nothing behind it and no sky is seen as the path tracer sees it: lit by the sun where
/// the background is empty, not cut away to black (M7 7.0d).
#[test]
fn fog_covers_an_empty_background() {
    let Some(mut r) = renderer() else {
        return;
    };
    let mut s = scattering_scene();
    let ids = s.world.entity_ids_sorted();
    let mesh = |&&e: &&_| s.world.get::<concordia_assets::MeshRenderer>(e).is_some();
    let wall = *ids.iter().find(mesh).unwrap();
    let eye = *ids
        .iter()
        .find(|&&e| s.world.get::<Camera>(e).is_some())
        .unwrap();
    s.world.despawn(wall).unwrap();
    let blue = Camera {
        clear: [0.0, 0.1, 0.5, 1.0],
        ..camera(perspective())
    };
    s.world.insert(eye, blue).unwrap();
    let reference = traced(&mut s, 512);
    let (up, down) = (
        mean(&reference, 0..8, 0..SIZE),
        mean(&reference, 56..SIZE, 0..SIZE),
    );
    assert!(down.x > 0.1, "the fog is lit: {down}");
    assert!(up.z > up.x, "the clear colour shows through: {up}");
    let image = s.render(&mut r, SIZE, SIZE);
    assert_blocks_match(&image, &reference, "an empty background");
}

/// Light scattered once toward the camera from the sun (shadowed by the plate: through cascades
/// and through virtual shadow maps) and a point light, against the path tracer: the image's mean
/// within 6%, each 8 × 8 block's within 12% (of the brighter), FLIP reported.
#[test]
fn fog_inscatter_matches_path_traced_single_scatter() {
    let Some(mut r) = renderer() else {
        return;
    };
    let mut s = scattering_scene();
    let reference = traced(&mut s, 512);
    for technique in [
        concordia_render::vsm::ShadowTechnique::csm,
        concordia_render::vsm::ShadowTechnique::vsm,
    ] {
        r.set_shadows(technique);
        let image = s.render(&mut r, SIZE, SIZE);
        let (got, want) = (
            mean(&image, 0..SIZE, 0..SIZE),
            mean(&reference, 0..SIZE, 0..SIZE),
        );
        assert!(want.x > 0.1, "the fog is lit: {want}");
        let flip = concordia_testkit::golden::flip_score(
            &concordia_testkit::golden::RgbaImage::new(SIZE, SIZE, reference.rgba.clone()).unwrap(),
            &concordia_testkit::golden::RgbaImage::new(SIZE, SIZE, image.rgba.clone()).unwrap(),
        )
        .unwrap();
        eprintln!("{technique:?}: mean {got} vs traced {want}; FLIP {flip:?}");
        assert!(
            (got - want).abs().max_element() <= 0.06 * want.max_element(),
            "{technique:?}: mean {got} vs traced {want}"
        );
        assert_blocks_match(&image, &reference, &format!("{technique:?}"));
    }
}

/// The plate's shadow reaches the fog: with the plate the sunlit fog above the view's middle is
/// darker than without it (the sun alone).
#[test]
fn fog_inscatter_is_shadowed() {
    let Some(mut r) = renderer() else {
        return;
    };
    for technique in [
        concordia_render::vsm::ShadowTechnique::csm,
        concordia_render::vsm::ShadowTechnique::vsm,
    ] {
        r.set_shadows(technique);
        let mut s = scattering_scene();
        let lamp = s
            .world
            .entity_ids_sorted()
            .into_iter()
            .find(|&e| s.world.get::<concordia_render::PointLight>(e).is_some())
            .unwrap();
        s.world.despawn(lamp).unwrap();
        let shadowed = s.render(&mut r, SIZE, SIZE);
        let plate = s
            .world
            .entity_ids_sorted()
            .into_iter()
            .filter(|&e| s.world.get::<concordia_assets::MeshRenderer>(e).is_some())
            .nth(1)
            .unwrap();
        s.world.despawn(plate).unwrap();
        let open = s.render(&mut r, SIZE, SIZE);
        let (a, b) = (
            mean(&shadowed, 0..SIZE / 2, 0..SIZE).x,
            mean(&open, 0..SIZE / 2, 0..SIZE).x,
        );
        assert!(a < 0.8 * b, "{technique:?}: shadowed {a} vs open {b}");
    }
}

/// Casting smoke shades the fog's in-scatter (M10 10.3b mutation follow-up): [`scattering_scene`]
/// without its lamp and plate, a row of nearly opaque smoke sprites where the plate was. With
/// `cast_shadows` the fog under the row is darker than with the same sprites not casting, under
/// CSM and VSM (the particles' layer is drawn before fog injects).
#[test]
fn particle_shadows_shade_the_fog() {
    let Some(mut r) = renderer() else {
        return;
    };
    let mask = concordia_rhi::CapsMask {
        fragment_atomics: true,
        ..Default::default()
    };
    let Some(mut masked) = common::renderer_masked(&mask) else {
        return;
    };
    r.set_shadows(concordia_render::vsm::ShadowTechnique::vsm);
    let scene = |casts: bool| {
        let mut s = scattering_scene();
        let gone: Vec<_> = s
            .world
            .entity_ids_sorted()
            .into_iter()
            .filter(|&e| s.world.get::<concordia_render::PointLight>(e).is_some())
            .chain(
                s.world
                    .entity_ids_sorted()
                    .into_iter()
                    .filter(|&e| s.world.get::<concordia_assets::MeshRenderer>(e).is_some())
                    .skip(1),
            )
            .collect();
        gone.into_iter().for_each(|e| s.world.despawn(e).unwrap());
        let white = s.material("smoke", unlit([1.0; 4]));
        let sprites = common::sparx::Sprites {
            count: 11,
            start: Vec3::new(-15.0, 4.0, -3.0),
            step: Vec3::new(3.0, 0.0, 0.0),
            size: [3.4, 3.4],
            even: [0.6, 0.6, 0.6, 0.95],
            odd: [0.6, 0.6, 0.6, 0.95],
            renderer: format!(
                "blend: PremultipliedAlpha, lighting: Unlit, facing: Camera, sort: None, \
                 cast_shadows: {casts}"
            ),
            ..Default::default()
        };
        let effect = sprites.add_edited(&mut s, &white, "smoke", |t| {
            t.replace(
                "bounds: (min: (-20.0, -20.0, -20.0), max: (20.0, 20.0, 20.0))",
                "bounds: (min: (-17.0, 2.0, -5.0), max: (17.0, 6.0, -1.0))",
            )
        });
        common::sparx::play(
            &mut s,
            &effect,
            Vec3::ZERO,
            common::sparx::fresh_generation(),
        );
        s
    };
    for (technique, r) in [
        (concordia_render::vsm::ShadowTechnique::vsm, &mut r),
        (concordia_render::vsm::ShadowTechnique::csm, &mut masked),
    ] {
        common::sparx::steps(r, 1, 1);
        let shaded = scene(true).render(r, SIZE, SIZE);
        assert_eq!(r.stats().shadows.technique, technique);
        common::sparx::steps(r, 1, 1);
        let open = scene(false).render(r, SIZE, SIZE);
        let (a, b) = (
            mean(&shaded, SIZE / 2..SIZE, 0..SIZE).x,
            mean(&open, SIZE / 2..SIZE, 0..SIZE).x,
        );
        eprintln!("{technique:?}: fog under casting smoke {a}, not casting {b}");
        assert!(a < 0.9 * b, "{technique:?}: casting {a} vs not {b}");
    }
}

/// [`scattering_scene`] with its plate a translucent screen (blended, orange, alpha 0.5) and no
/// point light: the sun reaches the fog under it through the screen's transmittance layer.
fn screen_scene() -> Scene {
    let mut s = scattering_scene();
    let lamp = s
        .world
        .entity_ids_sorted()
        .into_iter()
        .find(|&e| s.world.get::<concordia_render::PointLight>(e).is_some())
        .unwrap();
    s.world.despawn(lamp).unwrap();
    let mut screen = concordia_assets::Material::from_slab(concordia_assets::Slab {
        base_color: [0.9, 0.5, 0.2, 0.5],
        roughness: 0.8,
        ..concordia_assets::Slab::default()
    });
    screen.alpha_mode = concordia_assets::AlphaMode::Blend;
    screen.cull = concordia_assets::FaceCull::Disabled;
    let screen = s.material("screen", screen);
    let plate = s
        .world
        .entity_ids_sorted()
        .into_iter()
        .filter(|&e| s.world.get::<concordia_assets::MeshRenderer>(e).is_some())
        .nth(1)
        .unwrap();
    let mut mesh = s
        .world
        .get::<concordia_assets::MeshRenderer>(plate)
        .unwrap()
        .clone();
    mesh.material = screen;
    s.world.insert(plate, mesh).unwrap();
    s
}

/// A translucent screen over the sunlit fog (M10 10.3) lets its hue × (1 − alpha) of the sun into
/// the fog under it, as the path tracer does (closing 9.8a2's recorded difference): under CSM and
/// VSM, the image's mean within 6% and each 8 × 8 block's within 12% of the traced, and the fog
/// under the screen tinted as the traced fog is (red over blue within 3%).
#[test]
fn translucent_screen_shadows_the_fog_as_the_path_tracer_does() {
    let Some(mut r) = renderer() else {
        return;
    };
    r.set_shadows(concordia_render::vsm::ShadowTechnique::vsm);
    let mut s = screen_scene();
    let reference = traced(&mut s, 512);
    let mask = concordia_rhi::CapsMask {
        fragment_atomics: true,
        ..Default::default()
    };
    let Some(mut masked) = common::renderer_masked(&mask) else {
        return;
    };
    for (technique, r) in [
        (concordia_render::vsm::ShadowTechnique::vsm, &mut r),
        (concordia_render::vsm::ShadowTechnique::csm, &mut masked),
    ] {
        let image = s.render(r, SIZE, SIZE);
        assert_eq!(r.stats().shadows.technique, technique);
        let (got, want) = (
            mean(&image, 0..SIZE, 0..SIZE),
            mean(&reference, 0..SIZE, 0..SIZE),
        );
        let flip = concordia_testkit::golden::flip_score(
            &concordia_testkit::golden::RgbaImage::new(SIZE, SIZE, reference.rgba.clone()).unwrap(),
            &concordia_testkit::golden::RgbaImage::new(SIZE, SIZE, image.rgba.clone()).unwrap(),
        )
        .unwrap();
        let (under, traced_under) = (
            mean(&image, 0..SIZE / 4, 0..SIZE),
            mean(&reference, 0..SIZE / 4, 0..SIZE),
        );
        eprintln!(
            "{technique:?}: mean {got} vs traced {want}; under the screen {under} vs {traced_under}; FLIP {flip:?}"
        );
        // The sun lights only part of the fog under the screen, so its tint is mild there; the
        // renderer's red-to-blue ratio follows the tracer's.
        let (tint, traced_tint) = (under.x / under.z, traced_under.x / traced_under.z);
        assert!(
            traced_tint > 1.2,
            "the traced fog under the screen is tinted: {traced_under}"
        );
        assert!(
            (tint - traced_tint).abs() <= 0.03 * traced_tint,
            "{technique:?}: the fog's tint under the screen {tint} vs traced {traced_tint}"
        );
        assert!(
            (got - want).abs().max_element() <= 0.06 * want.max_element(),
            "{technique:?}: mean {got} vs traced {want}"
        );
        assert_blocks_match(&image, &reference, &format!("{technique:?}"));
    }
}

/// [`screen_scene`] lit by a shadowed spot light above the screen instead of the sun.
fn spot_screen_scene() -> Scene {
    let mut s = screen_scene();
    let sun = s
        .world
        .entity_ids_sorted()
        .into_iter()
        .find(|&e| s.world.get::<DirectionalLight>(e).is_some())
        .unwrap();
    s.world.despawn(sun).unwrap();
    let spot = s.entity(
        Vec3::new(0.0, 7.0, -3.0),
        Quat::from_rotation_arc(Vec3::NEG_Z, Vec3::new(0.0, -1.0, -0.2).normalize()),
        Vec3::ONE,
    );
    s.world
        .insert(
            spot,
            concordia_render::SpotLight {
                intensity_lumens: 3000.0,
                range: 15.0,
                inner_angle: 0.4,
                outer_angle: 0.7,
                shadows: Some(Default::default()),
                ..Default::default()
            },
        )
        .unwrap();
    s
}

/// A spot light's fog under a translucent screen takes the screen's layer too (VSM; M10 10.3
/// mutation follow-up): against the path tracer, the image's mean within 6% and the tint (red over
/// blue) within 3%.
#[test]
fn translucent_screen_tints_a_spot_lights_fog_as_the_path_tracer_does() {
    let Some(mut r) = renderer() else {
        return;
    };
    r.set_shadows(concordia_render::vsm::ShadowTechnique::vsm);
    let mut s = spot_screen_scene();
    let reference = traced(&mut s, 512);
    let image = s.render(&mut r, SIZE, SIZE);
    let stats = r.stats().shadows;
    assert_eq!(stats.transmittance_layers, 1, "the spot's layer: {stats:?}");
    let (got, want) = (
        mean(&image, 0..SIZE, 0..SIZE),
        mean(&reference, 0..SIZE, 0..SIZE),
    );
    let (tint, traced_tint) = (got.x / got.z, want.x / want.z);
    eprintln!("spot: mean {got} vs traced {want}; tint {tint} vs {traced_tint}");
    assert!(want.x > 0.02, "the spot lights the fog: {want}");
    assert!(
        traced_tint > 1.2,
        "the traced fog is tinted by the screen: {want}"
    );
    assert!(
        (got - want).abs().max_element() <= 0.06 * want.max_element(),
        "mean {got} vs traced {want}"
    );
    assert!(
        (tint - traced_tint).abs() <= 0.03 * traced_tint,
        "tint {tint} vs traced {traced_tint}"
    );
}

/// The camera slides 2 cm a frame through sunlit, shadowed fog: no pixel flickers (its change
/// from frame to frame stays smooth: the second difference is small) and each frame's mean moves
/// little.
#[test]
fn fog_is_stable_under_camera_motion() {
    let Some(mut r) = renderer() else {
        return;
    };
    for technique in [
        concordia_render::vsm::ShadowTechnique::csm,
        concordia_render::vsm::ShadowTechnique::vsm,
    ] {
        r.set_shadows(technique);
        let mut s = scattering_scene();
        let cam = s
            .world
            .entity_ids_sorted()
            .into_iter()
            .find(|&e| s.world.get::<Camera>(e).is_some())
            .unwrap();
        let frames: Vec<Image> = (0..10)
            .map(|k| {
                let eye = Vec3::new(0.02 * k as f32, EYE_Y, 0.0);
                s.aim(cam, eye, eye + Vec3::NEG_Z);
                s.render(&mut r, SIZE, SIZE)
            })
            .collect();
        let value = |i: &Image, x, y| linear(i, x, y).x;
        let (mut worst_flicker, mut worst_step) = (0.0f32, 0.0f32);
        for k in 1..frames.len() - 1 {
            let (a, b, c) = (&frames[k - 1], &frames[k], &frames[k + 1]);
            for y in 0..SIZE {
                for x in 0..SIZE {
                    let second = (value(a, x, y) - 2.0 * value(b, x, y) + value(c, x, y)).abs();
                    worst_flicker = worst_flicker.max(second);
                }
            }
            let step = (mean(b, 0..SIZE, 0..SIZE) - mean(a, 0..SIZE, 0..SIZE))
                .x
                .abs()
                / mean(a, 0..SIZE, 0..SIZE).x;
            worst_step = worst_step.max(step);
        }
        eprintln!(
            "{technique:?}: worst second difference {worst_flicker}, worst mean step {worst_step}"
        );
        assert!(
            worst_flicker <= 0.03,
            "{technique:?}: a pixel flickers by {worst_flicker}"
        );
        assert!(
            worst_step <= 0.01,
            "{technique:?}: the mean jumps by {worst_step}"
        );
    }
}

/// The scattering scene with an unlit panel 5 m ahead, `alpha` blended (None: no panel, Some(1):
/// opaque).
fn panel_scene(alpha: Option<f32>) -> Scene {
    let mut s = scattering_scene();
    if let Some(alpha) = alpha {
        let mode = if alpha < 1.0 {
            concordia_assets::AlphaMode::Blend
        } else {
            concordia_assets::AlphaMode::Opaque
        };
        let panel = s.material(
            "panel",
            common::M1 {
                alpha_mode: mode,
                ..unlit([0.6, 0.5, 0.4, alpha])
            },
        );
        s.mesh(
            "cube",
            panel,
            Vec3::new(0.0, EYE_Y, -5.0),
            Quat::IDENTITY,
            Vec3::new(2.0, 2.0, 0.02),
        );
    }
    s
}

/// A translucent surface in fog (9.8a1's seam): in front of black walls, a panel of coverage α
/// shows α × the same panel opaque plus (1 − α) × the frame without it, fog and all (its
/// transmittance and its scattered light both scale by coverage, which is single scattering's
/// answer: S(0..wall) = S(0..panel) + T(panel) S(panel..wall)); within 2% plus two 8-bit steps
/// over the panel's inside, and the fog shows on it.
#[test]
fn fog_applies_to_translucent_surfaces() {
    let Some(mut r) = renderer() else {
        return;
    };
    let alpha = 0.4;
    let opaque = panel_scene(Some(1.0)).render(&mut r, SIZE, SIZE);
    let none = panel_scene(None).render(&mut r, SIZE, SIZE);
    let mut blended_scene = panel_scene(Some(alpha));
    let blended = blended_scene.render(&mut r, SIZE, SIZE);
    let fog = blended_scene
        .world
        .entity_ids_sorted()
        .into_iter()
        .find(|&e| blended_scene.world.get::<Fog>(e).is_some())
        .unwrap();
    blended_scene.world.remove::<Fog>(fog).unwrap();
    let clear = blended_scene.render(&mut r, SIZE, SIZE);
    let mut worst = 0.0f32;
    let mut fog_shows = false;
    for y in 22..42 {
        for x in 22..42 {
            let want = linear(&opaque, x, y) * alpha + linear(&none, x, y) * (1.0 - alpha);
            let got = linear(&blended, x, y);
            for c in 0..3 {
                let code = pixel(&blended, x, y)[c];
                let step = srgb_to_linear(code.saturating_add(1)) - srgb_to_linear(code);
                let error = (got[c] - want[c]).abs();
                worst = worst.max(error);
                assert!(
                    error <= 0.02 * want[c] + 2.0 * step,
                    "({x}, {y}) channel {c}: {} vs α × opaque + (1 − α) × none = {}",
                    got[c],
                    want[c]
                );
            }
            fog_shows |= (got - linear(&clear, x, y)).abs().max_element() > 0.02;
        }
    }
    assert!(fog_shows, "the fog changes the translucent panel");
    eprintln!("translucent: worst absolute error {worst}");
}

/// The scattering scene with an unlit sprite of coverage `alpha` (opaque at 1) where 9.8a2's
/// panel stands, or none.
fn sprite_scene(alpha: Option<f32>) -> Scene {
    let mut s = scattering_scene();
    if let Some(alpha) = alpha {
        let white = s.material("sprite white", unlit([1.0; 4]));
        let sprites = common::sparx::Sprites {
            size: [2.0, 2.0],
            even: [0.6, 0.5, 0.4, alpha],
            ..common::sparx::Sprites::default()
        };
        let effect = sprites.add(&mut s, &white, &format!("fogged_{alpha}"));
        common::sparx::play(&mut s, &effect, Vec3::new(0.0, EYE_Y, -5.0), 0);
    }
    s
}

/// Fog applies to particles through `fogged` with their coverage (V6), as to translucent surfaces:
/// a sprite of coverage α shows α × the same sprite opaque plus (1 − α) × the frame without it,
/// fog and all, within 2% plus two 8-bit steps over its inside, and the fog shows on it.
#[test]
fn fog_applies_to_particles() {
    let Some(mut r) = renderer() else {
        return;
    };
    let alpha = 0.4;
    let render = |s: &mut Scene, r: &mut Renderer| {
        common::sparx::steps(r, 1, 1);
        s.render(r, SIZE, SIZE)
    };
    let opaque = render(&mut sprite_scene(Some(1.0)), &mut r);
    // Anchored to a surface: the opaque sprite is fogged as 9.8a2's opaque panel of its color
    // and place is (the fog's light in front of it included).
    let panel = panel_scene(Some(1.0)).render(&mut r, SIZE, SIZE);
    for y in 22..42 {
        for x in 22..42 {
            let (got, want) = (linear(&opaque, x, y), linear(&panel, x, y));
            for c in 0..3 {
                let code = pixel(&opaque, x, y)[c];
                let step = srgb_to_linear(code.saturating_add(1)) - srgb_to_linear(code);
                assert!(
                    (got[c] - want[c]).abs() <= 0.02 * want[c] + 2.0 * step,
                    "({x}, {y}) channel {c}: opaque sprite {} vs opaque panel {}",
                    got[c],
                    want[c]
                );
            }
        }
    }
    let none = render(&mut sprite_scene(None), &mut r);
    let mut blended_scene = sprite_scene(Some(alpha));
    let blended = render(&mut blended_scene, &mut r);
    let fog = blended_scene
        .world
        .entity_ids_sorted()
        .into_iter()
        .find(|&e| blended_scene.world.get::<Fog>(e).is_some())
        .unwrap();
    blended_scene.world.remove::<Fog>(fog).unwrap();
    let clear = blended_scene.render(&mut r, SIZE, SIZE);
    let mut fog_shows = false;
    for y in 22..42 {
        for x in 22..42 {
            let want = linear(&opaque, x, y) * alpha + linear(&none, x, y) * (1.0 - alpha);
            let got = linear(&blended, x, y);
            for c in 0..3 {
                let code = pixel(&blended, x, y)[c];
                let step = srgb_to_linear(code.saturating_add(1)) - srgb_to_linear(code);
                let error = (got[c] - want[c]).abs();
                assert!(
                    error <= 0.02 * want[c] + 2.0 * step,
                    "({x}, {y}) channel {c}: {} vs α × opaque + (1 − α) × none = {}",
                    got[c],
                    want[c]
                );
            }
            fog_shows |= (got - linear(&clear, x, y)).abs().max_element() > 0.02;
        }
    }
    assert!(fog_shows, "the fog changes the sprite");
}

/// Without fog, with `[render.fog]` off, or with zero density, frames are byte for byte what they
/// were and no fog pass runs; with fog both passes run.
#[test]
fn no_fog_leaves_frames_unchanged() {
    let Some(mut r) = renderer() else {
        return;
    };
    let mut s = scattering_scene();
    let fog = s
        .world
        .entity_ids_sorted()
        .into_iter()
        .find(|&e| s.world.get::<Fog>(e).is_some())
        .unwrap();
    let fogged = s.render(&mut r, SIZE, SIZE);
    let passes = |r: &Renderer| r.stats().passes;
    assert!(
        ["fog.inject", "fog.integrate"]
            .iter()
            .all(|p| passes(&r).iter().any(|n| n == p)),
        "{:?}",
        passes(&r)
    );
    s.world.remove::<Fog>(fog).unwrap();
    let plain = s.render(&mut r, SIZE, SIZE);
    assert!(!passes(&r).iter().any(|n| n.starts_with("fog.")));
    assert_ne!(plain.rgba, fogged.rgba, "fog shows");
    s.world
        .insert(
            fog,
            Fog {
                density: 0.0,
                ..Fog::default()
            },
        )
        .unwrap();
    assert_eq!(
        s.render(&mut r, SIZE, SIZE).rgba,
        plain.rgba,
        "zero density"
    );
    s.world.insert(fog, Fog::default()).unwrap();
    r.set_fog(FogSettings {
        enabled: false,
        ..FogSettings::default()
    })
    .unwrap();
    assert_eq!(
        s.render(&mut r, SIZE, SIZE).rgba,
        plain.rgba,
        "[render.fog] off"
    );
    assert!(!passes(&r).iter().any(|n| n.starts_with("fog.")));
}

/// `[render.fog]` values out of range are refused, naming the key; a bad `Fog` fails the frame
/// with a message naming its field.
#[test]
fn fog_settings_are_validated() {
    for (bad, word) in [
        (
            FogSettings {
                grid: [0, 90, 64],
                ..FogSettings::default()
            },
            "grid",
        ),
        (
            FogSettings {
                grid: [160, 90, 1],
                ..FogSettings::default()
            },
            "grid",
        ),
        (
            FogSettings {
                max_distance: f32::NAN,
                ..FogSettings::default()
            },
            "max_distance",
        ),
    ] {
        let err = bad.validate().unwrap_err().to_string();
        assert!(err.contains(word) && err.contains("[render.fog]"), "{err}");
    }
    assert!(FogSettings::default().validate().is_ok());
    let Some(mut r) = renderer() else {
        return;
    };
    assert!(
        r.set_fog(FogSettings {
            grid: [300, 1, 2],
            ..FogSettings::default()
        })
        .is_err()
    );
    let mut s = wall_scene(0.5, ortho());
    add_fog(
        &mut s,
        Fog {
            albedo: [2.0; 3],
            ..Fog::default()
        },
    );
    let rw = concordia_render::RenderWorld::extract(&s.world);
    let err = r
        .render(
            &rw,
            &mut s.assets,
            &concordia_render::RenderRequest {
                camera: None,
                view: None,
                width: 8,
                height: 8,
                overlays: None,
                view_mode: concordia_render::ViewMode::lit,
                debug: Vec::new(),
                rigs: Vec::new(),
                ui: Default::default(),
            },
        )
        .unwrap_err();
    assert!(err.to_string().contains("albedo"), "{err}");
}

/// Height fog (M21 21.44, Unreal's Exponential Height Fog) over an unlit wall matches the CPU
/// oracle pixel by pixel: the wall seen through `1 − e^(−τ)` of fog that shows its inscattering
/// colour (exponential, rising and depth falloff), within 1.5% plus one 8-bit step.
#[test]
fn height_fog_matches_the_cpu_oracle() {
    use concordia_render::{FogFalloff, HeightFog};
    let Some(mut r) = renderer() else {
        return;
    };
    let base = HeightFog {
        density: 0.1,
        height_falloff: 0.0,
        inscattering_color: [1.0, 0.25, 0.0],
        intensity: 0.5,
        ..HeightFog::default()
    };
    let fogs = [
        base.clone(),
        HeightFog {
            height_falloff: 0.5,
            base_height: 0.0,
            start_distance: 3.0,
            ..base.clone()
        },
        HeightFog {
            falloff: FogFalloff::Depth {
                begin: 4.0,
                end: 30.0,
                curve: 1.5,
            },
            max_opacity: 0.9,
            ..base
        },
    ];
    for fog in &fogs {
        let mut s = wall_scene(0.2, perspective());
        let id = s.world.spawn(&mut s.ids).unwrap();
        s.world.insert(id, fog.clone()).unwrap();
        let image = s.render(&mut r, SIZE, SIZE);
        for y in (2..SIZE).step_by(6) {
            for x in (2..SIZE).step_by(6) {
                let (from, dir) = pixel_ray(perspective(), x, y);
                let want = fog
                    .sample(from, dir, WALL / -dir.z, (0.0, None, Vec3::ZERO))
                    .apply(Vec3::splat(0.2));
                let got = linear(&image, x, y);
                for c in 0..2 {
                    let code = pixel(&image, x, y)[c];
                    let step = srgb_to_linear(code.saturating_add(1)) - got[c];
                    assert!(
                        (got[c] - want[c]).abs() <= 0.015 * want[c] + step,
                        "{fog:?} ({x}, {y}) channel {c}: {got} vs the oracle's {want}"
                    );
                }
            }
        }
    }
}

/// Height fog switches the froxel volume at run time (Unreal's `bEnableVolumetricFog`): with
/// `volumetric: false` a world's `Fog` draws nothing (the frame is the fog-free one, byte for
/// byte), with `true` it draws again.
#[test]
fn height_fog_switches_the_volumetric_fog_at_run_time() {
    use concordia_render::HeightFog;
    let Some(mut r) = renderer() else {
        return;
    };
    let clear = wall_scene(0.6, perspective()).render(&mut r, SIZE, SIZE);
    let mut s = wall_scene(0.6, perspective());
    add_fog(
        &mut s,
        Fog {
            density: 0.1,
            albedo: [0.0; 3],
            ..Fog::default()
        },
    );
    let switch = s.world.spawn(&mut s.ids).unwrap();
    let off = HeightFog {
        density: 0.0,
        volumetric: false,
        ..HeightFog::default()
    };
    s.world.insert(switch, off.clone()).unwrap();
    let switched_off = s.render(&mut r, SIZE, SIZE);
    assert_eq!(
        switched_off.rgba, clear.rgba,
        "volumetric fog off: no froxel fog"
    );
    s.world
        .insert(
            switch,
            HeightFog {
                volumetric: true,
                ..off
            },
        )
        .unwrap();
    let on = s.render(&mut r, SIZE, SIZE);
    let centre = |i: &Image| pixel(i, SIZE / 2, SIZE / 2)[0];
    assert!(
        centre(&on) + 20 < centre(&clear),
        "volumetric fog on: the absorbing fog darkens the wall ({} vs {})",
        centre(&on),
        centre(&clear)
    );
}
