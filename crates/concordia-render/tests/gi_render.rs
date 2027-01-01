//! Probe GI in the renderer (M4 4.8b): `[render] gi = "probes"` lights what only bounced light
//! reaches.

mod common;

use common::{M1, Scene};
use concordia_core::math::{Quat, Vec3};
use concordia_render::gi::{Gi, GiSettings, GiTechnique};
use concordia_render::temporal::{Temporal, TemporalBackend};
use concordia_render::vsm::ShadowTechnique;
use concordia_render::{Camera, DirectionalLight, Image, Msaa, PointLight, Projection, SpotLight};
use concordia_render_types::{CascadeSettings, LocalShadowSettings};
use concordia_scene::builtin::Transform;

const SIZE: (u32, u32) = (240, 160);

fn white() -> M1 {
    M1 {
        base_color: [0.8, 0.8, 0.8, 1.0],
        metallic: 0.0,
        roughness: 0.9,
        ..Default::default()
    }
}

/// A 5 m room open toward the camera, lit only by a spot shining straight down on the floor.
fn room() -> Scene {
    let mut scene = Scene::new();
    let w = scene.material("white", white());
    for (at, size) in [
        ([0.0, -0.1, 0.0], [5.4, 0.2, 5.4]),
        ([0.0, 5.1, 0.0], [5.4, 0.2, 5.4]),
        ([0.0, 2.5, -2.6], [5.4, 5.4, 0.2]),
        ([-2.6, 2.5, 0.0], [0.2, 5.4, 5.4]),
        ([2.6, 2.5, 0.0], [0.2, 5.4, 5.4]),
    ] {
        scene.mesh(
            "cube",
            w.clone(),
            Vec3::from(at),
            Quat::IDENTITY,
            Vec3::from(size),
        );
    }
    let lamp = scene.entity(
        Vec3::new(0.0, 4.8, 0.0),
        Quat::from_rotation_arc(Vec3::NEG_Z, Vec3::NEG_Y),
        Vec3::ONE,
    );
    scene
        .world
        .insert(
            lamp,
            SpotLight {
                intensity_lumens: 4000.0,
                range: 12.0,
                inner_angle: 0.4,
                outer_angle: 0.6,
                ..SpotLight::default()
            },
        )
        .unwrap();
    scene.camera(
        Vec3::new(0.0, 2.5, 9.0),
        Vec3::new(0.0, 2.5, 0.0),
        // EV 2: the floor (about 3 nits) and the bounce-lit ceiling (about 1 nit) both read well.
        Camera {
            exposure_ev100: 2.0,
            msaa: Msaa::Off,
            ..Camera::reference()
        },
    );
    scene
}

/// Mean luma (0..255) of rows `rows` of `image`.
fn band(image: &Image, rows: std::ops::Range<u32>) -> f32 {
    let mut sum = 0.0;
    let mut n = 0.0;
    for y in rows {
        for x in image.width / 4..image.width * 3 / 4 {
            let p = ((y * image.width + x) * 4) as usize;
            let c = &image.rgba[p..p + 3];
            sum += 0.2126 * c[0] as f32 + 0.7152 * c[1] as f32 + 0.0722 * c[2] as f32;
            n += 1.0;
        }
    }
    sum / n
}

fn probes() -> Gi {
    Gi {
        tier: None,
        technique: GiTechnique::probes,
        settings: GiSettings {
            probes: [6, 6, 6],
            spacing: 0.9,
            center: Some([0.0, 2.5, 0.0]),
            ..GiSettings::default()
        },
    }
}

#[test]
fn gi_lights_what_only_bounced_light_reaches() {
    let Some(mut renderer) = common::renderer() else {
        return;
    };
    let mut scene = room();
    let dark = scene.render(&mut renderer, SIZE.0, SIZE.1);
    renderer.set_gi(probes()).unwrap();
    let mut lit = dark.clone();
    for _ in 0..40 {
        lit = scene.render(&mut renderer, SIZE.0, SIZE.1);
    }
    // The ceiling (the image's top band) sees no direct light; with GI the floor's bounce lights it.
    let (before, after) = (band(&dark, 8..28), band(&lit, 8..28));
    println!("ceiling luma: without GI {before:.1}, with GI {after:.1}");
    assert!(after > 3.0 * before + 8.0, "ceiling {before} → {after}");
    // Turning GI off again restores the image without it.
    renderer.set_gi(Gi::default()).unwrap();
    let off = scene.render(&mut renderer, SIZE.0, SIZE.1);
    assert_eq!(off.rgba, dark.rgba);
}

#[test]
fn gi_settings_refuse_out_of_range_values() {
    let Some(mut renderer) = common::renderer() else {
        return;
    };
    for bad in [
        GiSettings {
            rays: 0,
            ..GiSettings::default()
        },
        GiSettings {
            probes: [0, 8, 8],
            ..GiSettings::default()
        },
        GiSettings {
            spacing: -1.0,
            ..GiSettings::default()
        },
    ] {
        let gi = Gi {
            tier: None,
            technique: GiTechnique::probes,
            settings: bad,
        };
        assert!(renderer.set_gi(gi).is_err(), "{bad:?}");
    }
}

/// Two rooms side by side sharing a 0.1 m wall: the left lit by a spot on its floor, the right
/// dark. Probe GI must not leak light through the wall: the dark room's walls stay at or below
/// 2% of the lit room's luminance (`gi_light_leak_test_thin_wall`).
#[test]
fn gi_light_leak_test_thin_wall() {
    let Some(mut renderer) = common::renderer() else {
        return;
    };
    let mut scene = Scene::new();
    let w = scene.material("white", white());
    // Floor, ceiling and back across both rooms; outer walls; the shared wall at x = 0.
    for (at, size) in [
        ([0.0, -0.1, 0.0], [10.4, 0.2, 5.4]),
        ([0.0, 5.1, 0.0], [10.4, 0.2, 5.4]),
        ([0.0, 2.5, -2.6], [10.4, 5.4, 0.2]),
        ([-5.1, 2.5, 0.0], [0.2, 5.4, 5.4]),
        ([5.1, 2.5, 0.0], [0.2, 5.4, 5.4]),
        ([0.0, 2.5, 0.0], [0.1, 5.4, 5.4]),
    ] {
        scene.mesh(
            "cube",
            w.clone(),
            Vec3::from(at),
            Quat::IDENTITY,
            Vec3::from(size),
        );
    }
    let lamp = scene.entity(
        Vec3::new(-2.5, 4.8, 0.0),
        Quat::from_rotation_arc(Vec3::NEG_Z, Vec3::NEG_Y),
        Vec3::ONE,
    );
    scene
        .world
        .insert(
            lamp,
            SpotLight {
                intensity_lumens: 8000.0,
                range: 12.0,
                inner_angle: 0.5,
                outer_angle: 0.7,
                ..SpotLight::default()
            },
        )
        .unwrap();
    scene.camera(
        Vec3::new(0.0, 2.5, 12.0),
        Vec3::new(0.0, 2.5, 0.0),
        Camera {
            exposure_ev100: 2.0,
            msaa: Msaa::Off,
            ..Camera::reference()
        },
    );
    renderer
        .set_gi(Gi {
            tier: None,
            technique: GiTechnique::probes,
            settings: GiSettings {
                probes: [12, 6, 6],
                spacing: 0.9,
                center: Some([0.0, 2.5, 0.0]),
                ..GiSettings::default()
            },
        })
        .unwrap();
    let mut image = scene.render(&mut renderer, SIZE.0, SIZE.1);
    for _ in 0..10 {
        image = scene.render(&mut renderer, SIZE.0, SIZE.1);
    }
    // The back walls of each room, at mid height (the image's left and right thirds).
    let wall = |x0: u32, x1: u32| {
        let rows = SIZE.1 * 2 / 5..SIZE.1 * 3 / 5;
        let mut sum = 0.0;
        let mut n = 0.0;
        for y in rows {
            for x in x0..x1 {
                let p = ((y * image.width + x) * 4) as usize;
                let c = &image.rgba[p..p + 3];
                sum += linear(c[0]) * 0.2126 + linear(c[1]) * 0.7152 + linear(c[2]) * 0.0722;
                n += 1.0;
            }
        }
        sum / n
    };
    let (lit, dark) = (
        wall(SIZE.0 / 5, SIZE.0 * 2 / 5),
        wall(SIZE.0 * 3 / 5, SIZE.0 * 4 / 5),
    );
    println!("back walls: lit {lit:.4}, dark {dark:.4}");
    assert!(lit > 0.02, "the lit room is lit: {lit}");
    assert!(
        dark <= 0.02 * lit,
        "light leaks through the wall: {dark} vs {lit}"
    );
}

/// A lamp sealed in a lantern's head over a floor with a post on it, in the dark. `near` is how near
/// the lamp things cast no shadow. Returns the floor's light in the open and behind the post.
fn lantern(
    renderer: &mut concordia_render::Renderer,
    technique: GiTechnique,
    near: f32,
) -> (f32, f32) {
    let mut scene = Scene::new();
    let w = scene.material("white", white());
    for (at, size) in [
        ([0.0, -0.1, 0.0], [8.0, 0.2, 8.0]),
        ([0.0, 3.0, 0.0], [0.5, 0.5, 0.5]),
        ([1.0, 0.75, 0.0], [0.2, 1.5, 0.6]),
    ] {
        scene.mesh(
            "cube",
            w.clone(),
            Vec3::from(at),
            Quat::IDENTITY,
            Vec3::from(size),
        );
    }
    let lamp = scene.entity(Vec3::new(0.0, 3.0, 0.0), Quat::IDENTITY, Vec3::ONE);
    let light = PointLight {
        intensity_lumens: 4000.0,
        range: 14.0,
        shadows: Some(LocalShadowSettings {
            near,
            ..Default::default()
        }),
        ..PointLight::default()
    };
    scene.world.insert(lamp, light).unwrap();
    // Straight down from 10 m: the floor is 8 m of a 10 m wide view.
    scene.camera(
        Vec3::new(0.0, 10.0, 0.01),
        Vec3::ZERO,
        Camera {
            exposure_ev100: 4.0,
            msaa: Msaa::Off,
            projection: Projection::Perspective {
                fov_y: 0.9273,
                near: 0.1,
                far: 50.0,
            },
            ..Camera::reference()
        },
    );
    renderer.set_shadows(ShadowTechnique::vsm);
    renderer
        .set_gi(Gi {
            technique,
            ..Gi::default()
        })
        .unwrap();
    let mut image = scene.render(renderer, 200, 200);
    for _ in 0..20 {
        image = scene.render(renderer, 200, 200);
    }
    common::screenshot("m7", &format!("lantern_{technique:?}_{near}"), &image);
    let at = |x: f32, z: f32| {
        common::linear_pixel(&image, (100.0 + x * 20.0) as u32, (100.0 + z * 20.0) as u32)[1]
    };
    // The post's top hides part of its shadow from above; 1.7 m out is behind it.
    (at(-1.7, 0.0), at(1.7, 0.0))
}

/// What is nearer a light than its shadows' `near` lets its light through, and everything farther
/// still casts: a street lamp lights the street and the posts on it throw shadows (M7).
#[test]
fn a_lanterns_head_within_near_lets_its_light_out() {
    let Some(mut renderer) = common::renderer() else {
        return;
    };
    for technique in [GiTechnique::off, GiTechnique::photon] {
        let (sealed, _) = lantern(&mut renderer, technique, 0.05);
        let (open, behind) = lantern(&mut renderer, technique, 0.6);
        println!("{technique:?}: sealed {sealed:.4}, open {open:.4}, behind the post {behind:.4}");
        assert!(sealed < 0.02, "the head holds its light in: {sealed}");
        assert!(open > 0.1, "the head lets its light out: {open}");
        assert!(behind < 0.35 * open, "the post casts: {behind} of {open}");
    }
}

/// A closed room under a thin roof in full sun, one skylight in it, drawn as a game draws it (the
/// camera shifted for anti-aliasing): the seam between wall and ceiling shows no bright dots or
/// bars. Rays of bounced light must start in the room and take the light of the side they see,
/// and the sun's shadow must hold right under the roof.
#[test]
fn a_sunlit_roof_leaks_no_light_along_the_ceilings_seam() {
    let Some(mut renderer) = common::renderer() else {
        return;
    };
    let mut scene = Scene::new();
    let w = scene.material(
        "plaster",
        M1 {
            base_color: [0.5, 0.5, 0.5, 1.0],
            ..white()
        },
    );
    for (at, size) in [
        ([0.0, -0.15, 0.0], [10.6, 0.3, 10.6]),
        ([0.0, 2.5, -5.15], [10.6, 5.0, 0.3]),
        ([0.0, 2.5, 5.15], [10.6, 5.0, 0.3]),
        ([-5.15, 2.5, 0.0], [0.3, 5.0, 10.0]),
        ([5.15, 2.5, 0.0], [0.3, 5.0, 10.0]),
        ([-3.0, 5.15, 0.0], [4.6, 0.3, 10.6]),
        ([3.0, 5.15, 0.0], [4.6, 0.3, 10.6]),
        ([0.0, 5.15, -3.4], [1.4, 0.3, 3.8]),
        ([0.0, 5.15, 3.4], [1.4, 0.3, 3.8]),
    ] {
        scene.mesh(
            "cube",
            w.clone(),
            Vec3::from(at),
            Quat::IDENTITY,
            Vec3::from(size),
        );
    }
    let sun = scene.sun(Vec3::new(0.0, -0.993, -0.119), 100_000.0);
    scene
        .world
        .get_mut::<DirectionalLight>(sun)
        .unwrap()
        .shadows = Some(CascadeSettings {
        cascades: 3,
        max_distance: 40.0,
        normal_bias: 1.5,
        ..CascadeSettings::default()
    });
    let camera = scene.camera(
        Vec3::new(0.6, 1.7, 4.6),
        Vec3::new(-0.69, 1.915, -5.31),
        Camera {
            exposure_ev100: 11.0,
            projection: Projection::Perspective {
                fov_y: 1.0,
                near: 0.1,
                far: 50.0,
            },
            ..Camera::reference()
        },
    );
    renderer
        .set_gi(Gi {
            technique: GiTechnique::photon,
            ..Gi::default()
        })
        .unwrap();
    renderer.set_shadows(ShadowTechnique::vsm);
    for (name, msaa, backend) in [
        ("temporal", Msaa::Off, TemporalBackend::own),
        ("msaa", Msaa::X4, TemporalBackend::off),
    ] {
        let mut drawn = scene.world.get::<Camera>(camera).unwrap().clone();
        drawn.msaa = msaa;
        scene.world.insert(camera, drawn).unwrap();
        renderer.set_temporal(Temporal {
            backend,
            ..Temporal::default()
        });
        for _ in 0..60 {
            scene.render(&mut renderer, 96, 54);
        }
        let mut worst = (0.0f32, 0, 0);
        for _ in 0..8 {
            // A fresh size each time: no history hides a ray that went astray.
            scene.render(&mut renderer, 96, 54);
            let image = scene.render(&mut renderer, 480, 270);
            common::screenshot("m7", &format!("sunlit_roof_{name}"), &image);
            let found = brightest_against_its_rows(&image);
            if found.0 > worst.0 {
                worst = found;
            }
        }
        println!("{name}: brightest against its surroundings: {worst:?}");
        // One frame's noise in a dark corner reaches 1.7; the leaks this guards against 4 to 15.
        assert!(
            worst.0 < 2.5,
            "{name}: light leaks along the seam: {worst:?}"
        );
    }
}

/// How much brighter than the pixels 6 rows above and below it a pixel near the ceiling's seams
/// is, at most, and where (the skylight's columns left out).
fn brightest_against_its_rows(image: &Image) -> (f32, u32, u32) {
    let lum = |x: u32, y: u32| {
        let c = common::linear_pixel(image, x, y);
        c[0] * 0.2126 + c[1] * 0.7152 + c[2] * 0.0722
    };
    let mut worst = (0.0f32, 0, 0);
    for x in (24..180).chain(300..456) {
        for y in 8..90 {
            let ratio = lum(x, y) / lum(x, y - 6).max(lum(x, y + 6)).max(1e-4);
            if ratio > worst.0 {
                worst = (ratio, x, y);
            }
        }
    }
    worst
}

/// sRGB to linear.
fn linear(c: u8) -> f32 {
    let c = f32::from(c) / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// A still scene with GI doesn't flicker: over 60 frames each pixel's luma varies little
/// (`gi_temporal_stability`).
#[test]
fn gi_temporal_stability() {
    let Some(mut renderer) = common::renderer() else {
        return;
    };
    let mut scene = room();
    renderer.set_gi(probes()).unwrap();
    for _ in 0..10 {
        scene.render(&mut renderer, SIZE.0, SIZE.1);
    }
    let frames: Vec<Image> = (0..60)
        .map(|_| scene.render(&mut renderer, SIZE.0, SIZE.1))
        .collect();
    let pixels = (SIZE.0 * SIZE.1) as usize;
    let mut worst = 0.0f32;
    let mut mean_sd = 0.0f32;
    for p in 0..pixels {
        let lumas: Vec<f32> = frames
            .iter()
            .map(|f| {
                let c = &f.rgba[p * 4..p * 4 + 3];
                0.2126 * c[0] as f32 + 0.7152 * c[1] as f32 + 0.0722 * c[2] as f32
            })
            .collect();
        let mean = lumas.iter().sum::<f32>() / lumas.len() as f32;
        let var = lumas.iter().map(|l| (l - mean).powi(2)).sum::<f32>() / lumas.len() as f32;
        worst = worst.max(var.sqrt());
        mean_sd += var.sqrt() / pixels as f32;
    }
    println!(
        "luma standard deviation over 60 frames: mean {mean_sd:.3}, worst {worst:.3} (of 255)"
    );
    assert!(mean_sd <= 0.5, "flicker: mean sd {mean_sd}");
    assert!(worst <= 4.0, "flicker: worst sd {worst}");
}

/// The probe update traces with hardware ray queries where the device has them and the software
/// BVH otherwise; both see the same scene, so the pictures match (`gi_software_bvh_fallback_
/// matches_ray_query_path`, mean FLIP ≤ 0.02).
#[test]
fn gi_software_bvh_fallback_matches_ray_query_path() {
    let Some(mut hardware) = common::renderer() else {
        return;
    };
    let software_mask = concordia_rhi::CapsMask {
        ray_tracing: true,
        ..Default::default()
    };
    let Some(mut software) = common::renderer_masked(&software_mask) else {
        return;
    };
    let shot = |r: &mut concordia_render::Renderer| {
        let mut scene = room();
        r.set_gi(probes()).unwrap();
        let mut image = scene.render(r, SIZE.0, SIZE.1);
        for _ in 0..10 {
            image = scene.render(r, SIZE.0, SIZE.1);
        }
        image
    };
    let (hw, sw) = (shot(&mut hardware), shot(&mut software));
    let ran = |r: &concordia_render::Renderer| r.gi_ray_queries();
    println!(
        "ray queries: hardware renderer {}, masked {}",
        ran(&hardware),
        ran(&software)
    );
    assert!(!ran(&software), "masked: the software BVH");
    if common::device().is_some_and(|d| d.caps().ray_tracing) {
        assert!(ran(&hardware), "the device has ray queries: GI uses them");
    }
    let to = |i: &Image| {
        concordia_testkit::golden::RgbaImage::new(i.width, i.height, i.rgba.clone()).unwrap()
    };
    let score = concordia_testkit::golden::flip_score(&to(&sw), &to(&hw)).unwrap();
    println!(
        "hardware against software: mean FLIP {:.4}, p99 {:.4}",
        score.mean, score.p99
    );
    assert!(score.mean <= 0.02, "{score:?}");
}

/// Frames that overlap on the GPU light a scene in motion exactly as frames drawn one at a time:
/// preparing a frame never changes what the ones still drawing read (M19).
#[test]
fn overlapping_frames_light_the_scene_like_separate_ones() {
    let light = |frames: usize| {
        let mut renderer = common::renderer()?;
        renderer.set_frames_in_flight(frames).unwrap();
        renderer
            .set_gi(Gi {
                tier: None,
                technique: GiTechnique::probes,
                settings: GiSettings {
                    turns: 4,
                    ..GiSettings::default()
                },
            })
            .unwrap();
        let mut scene = Scene::new();
        let grey = scene.material("white", white());
        let up = Quat::IDENTITY;
        scene.mesh("plane", grey.clone(), Vec3::ZERO, up, Vec3::splat(20.0));
        let boxes: Vec<_> = (0..6)
            .map(|k| scene.mesh("cube", grey.clone(), Vec3::X * k as f32, up, Vec3::ONE))
            .collect();
        let lamp = scene.entity(Vec3::new(0.0, 3.0, 0.0), up, Vec3::ONE);
        let point = concordia_render::PointLight {
            intensity_lumens: 4000.0,
            range: 14.0,
            ..Default::default()
        };
        scene.world.insert(lamp, point).unwrap();
        scene.camera(
            Vec3::new(0.0, 6.0, 9.0),
            Vec3::ZERO,
            Camera {
                exposure_ev100: 3.0,
                msaa: Msaa::Off,
                ..Camera::reference()
            },
        );
        let request = concordia_render::RenderRequest {
            camera: None,
            view: None,
            width: SIZE.0,
            height: SIZE.1,
            overlays: None,
            view_mode: concordia_render::ViewMode::lit,
            debug: Vec::new(),
            rigs: Vec::new(),
            ui: Default::default(),
        };
        for frame in 0..48 {
            for (k, b) in boxes.iter().enumerate() {
                let angle = frame as f32 * 0.1 + k as f32;
                let at = Vec3::new(angle.sin(), 0.2, angle.cos()) * 3.0;
                let placed = scene.world.get_mut::<Transform>(*b).unwrap();
                placed.translation = at;
            }
            let world = concordia_render::RenderWorld::extract(&scene.world);
            renderer
                .render_offscreen(&world, &mut scene.assets, &request, Default::default())
                .unwrap();
        }
        Some(scene.render(&mut renderer, SIZE.0, SIZE.1).rgba)
    };
    let (Some(one), Some(two)) = (light(1), light(2)) else {
        return;
    };
    let worst = one.iter().zip(&two).map(|(a, b)| a.abs_diff(*b)).max();
    assert_eq!(worst, Some(0), "overlapping changes the light");
}

/// Lighting a lamp and its burning out show in the bounce light within half a second at low
/// quality, where probes take turns and otherwise average slowly (M19).
#[test]
fn bounce_light_follows_a_lamp_that_switches() {
    let Some(mut renderer) = common::renderer() else {
        return;
    };
    let gi = Gi {
        tier: None,
        technique: GiTechnique::probes,
        settings: GiSettings {
            rays: 128,
            turns: 4,
            ..GiSettings::default()
        },
    };
    renderer.set_gi(gi).unwrap();
    let mut scene = Scene::new();
    let grey = scene.material("white", white());
    let up = Quat::IDENTITY;
    scene.mesh("plane", grey.clone(), Vec3::ZERO, up, Vec3::splat(20.0));
    // Seen from above, the slab's top gets the lamp's light only by way of the floor and wall.
    scene.mesh(
        "cube",
        grey.clone(),
        Vec3::new(0.0, 2.0, 0.0),
        up,
        Vec3::new(3.0, 0.2, 3.0),
    );
    scene.mesh(
        "cube",
        grey,
        Vec3::new(-3.0, 2.0, 0.0),
        up,
        Vec3::new(0.2, 4.0, 6.0),
    );
    let lamp = scene.entity(Vec3::new(0.0, 1.0, 0.0), up, Vec3::ONE);
    scene.camera(
        Vec3::new(1.0, 6.0, 0.5),
        Vec3::new(0.0, 2.0, 0.0),
        Camera {
            exposure_ev100: -5.0,
            msaa: Msaa::Off,
            ..Camera::reference()
        },
    );
    let mut shine = |intensity_lumens: f32, frames: u32| {
        let light = concordia_render::PointLight {
            intensity_lumens,
            range: 14.0,
            shadows: Some(Default::default()),
            ..Default::default()
        };
        scene.world.insert(lamp, light).unwrap();
        let mut image = Vec::new();
        for _ in 0..frames {
            image = scene.render(&mut renderer, SIZE.0, SIZE.1).rgba;
        }
        let (w, h) = (SIZE.0 as usize, SIZE.1 as usize);
        let at = |x: usize, y: usize| f64::from(image[(y * w + x) * 4 + 1]);
        let middle =
            (h * 3 / 8..h * 5 / 8).flat_map(|y| (w * 3 / 8..w * 5 / 8).map(move |x| (x, y)));
        middle.clone().map(|(x, y)| at(x, y)).sum::<f64>() / middle.count() as f64
    };
    let dark = shine(0.0, 8);
    let (soon, settled) = (shine(2400.0, 30), shine(2400.0, 300));
    let (out, dark_again) = (shine(0.0, 30), shine(0.0, 300));
    println!("dark {dark}; lit {soon}, then {settled}; out {out}, then {dark_again}");
    assert!(settled > dark + 20.0, "the lamp's bounce light shows");
    assert!(
        (soon - settled).abs() < 0.1 * settled,
        "lit: {soon} of {settled}"
    );
    // 0.15 on screen is about 2% of the light.
    assert!(
        out - dark < 0.15 * (settled - dark),
        "out: {out}, from {settled}"
    );
}

/// Something that starts to move doesn't make the light elsewhere jump at low quality, where a
/// probe's few rays are too noisy to blend fast (M19).
#[test]
fn a_distant_move_leaves_a_lamp_lit_ground_steady() {
    let Some(mut renderer) = common::renderer() else {
        return;
    };
    let gi = Gi {
        tier: None,
        technique: GiTechnique::probes,
        settings: GiSettings {
            rays: 128,
            turns: 4,
            ..GiSettings::default()
        },
    };
    renderer.set_gi(gi).unwrap();
    let mut scene = Scene::new();
    let grey = scene.material("white", white());
    let up = Quat::IDENTITY;
    scene.mesh("plane", grey.clone(), Vec3::ZERO, up, Vec3::splat(40.0));
    let cap = Vec3::new(0.5, 0.1, 0.5);
    scene.mesh("cube", grey.clone(), Vec3::new(0.0, 3.1, -2.0), up, cap);
    let wagon = scene.mesh("cube", grey, Vec3::new(9.0, 0.5, 0.0), up, Vec3::ONE);
    let lamp = scene.entity(Vec3::new(0.0, 2.95, -2.0), up, Vec3::ONE);
    let light = concordia_render::PointLight {
        intensity_lumens: 2400.0,
        range: 14.0,
        ..Default::default()
    };
    scene.world.insert(lamp, light).unwrap();
    scene.camera(
        Vec3::new(0.0, 6.0, 4.0),
        Vec3::new(0.0, 0.0, 0.0),
        Camera {
            exposure_ev100: 1.0,
            msaa: Msaa::Off,
            ..Camera::reference()
        },
    );
    let (w, h) = (SIZE.0 as usize, SIZE.1 as usize);
    // The mean of each 16 × 16 block of the picture.
    let mut blocks = |scene: &mut Scene| -> Vec<f32> {
        let image = scene.render(&mut renderer, SIZE.0, SIZE.1).rgba;
        let mean = |bx: usize, by: usize| {
            let row = |y: usize| (0..16).map(move |x| (y * w + bx * 16 + x) * 4 + 1);
            let at = (by * 16..by * 16 + 16).flat_map(row);
            at.map(|k| f32::from(image[k])).sum::<f32>() / 256.0
        };
        let rows = (0..h / 16).flat_map(|y| (0..w / 16).map(move |x| (x, y)));
        rows.map(|(x, y)| mean(x, y)).collect()
    };
    for _ in 0..60 {
        blocks(&mut scene);
    }
    // The largest change between frames while the wagon stands, then as it sets off.
    let mut last = blocks(&mut scene);
    let mut watch = |speed: f32| {
        let mut worst = 0.0f32;
        for frame in 0..24 {
            let placed = scene.world.get_mut::<Transform>(wagon).unwrap();
            placed.translation.z = speed * frame as f32;
            let now = blocks(&mut scene);
            let steps = now.iter().zip(&last).map(|(a, b)| (a - b).abs());
            worst = steps.fold(worst, f32::max);
            last = now;
        }
        worst
    };
    let (still, moving) = (watch(0.0), watch(0.05));
    println!("the largest change between frames: {still:.2} of 255 still, {moving:.2} moving");
    assert!(
        moving < still + 1.0,
        "light jumps by {moving}, {still} at rest"
    );
    assert!(moving < 2.0, "light jumps by {moving}");
}
