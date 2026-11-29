//! Indirect-only renders (M9 9.6c): everything except the lights' (punctual and sun) direct light
//! and the emission seen at the first surface, and black where camera rays miss; light from the sky
//! and from emitting surfaces onto the first surface stays, as the renderer's GI adds it. On every
//! backend.

mod common;

use common::{backends, lit_material};
use concordia_core::math::{Mat4, Vec3};
use concordia_pathtrace::{Backend, EnvMap, HdrImage, LightPaths, Scene, SceneBuilder, Settings};
use concordia_render_types::{Camera, DirectionalLight, PointLight, Projection};

fn settings(max_bounces: u32, light: LightPaths) -> Settings {
    Settings {
        width: 32,
        height: 24,
        spp: 16,
        seed: 3,
        max_bounces,
        threads: None,
        firefly_cap: None,
        light,
    }
}

/// What a scene holds besides its floor and a box on it.
struct Lighting {
    lights: bool,
    sky: bool,
    glow: bool,
}

/// A floor and a red box, with a point light and a sun, a sky, and a glowing panel as asked; the
/// camera sees the floor, the box, the panel and past the floor's edge.
fn room(l: &Lighting) -> Scene {
    let mut b = SceneBuilder::new();
    let cube = match concordia_assets::Builtin::of(&"builtin:mesh/cube".parse().unwrap()) {
        Some(concordia_assets::BuiltinAsset::Mesh(m)) => b.mesh(&m).unwrap(),
        _ => panic!("the built-in cube"),
    };
    let grey = b.material(&lit_material([0.6, 0.6, 0.6], 0.0)).unwrap();
    let red = b.material(&lit_material([0.7, 0.2, 0.1], 0.0)).unwrap();
    let place = |at: Vec3, scale: Vec3| {
        Mat4::from_scale_rotation_translation(scale, Default::default(), at)
    };
    b.instance(
        cube,
        place(Vec3::new(0.0, -0.1, 0.0), Vec3::new(4.0, 0.2, 4.0)),
        grey,
    );
    b.instance(cube, place(Vec3::new(-0.6, 0.5, 0.0), Vec3::ONE), red);
    if l.glow {
        let glow = b.material(&lit_material([0.2, 0.2, 0.2], 20.0)).unwrap();
        b.instance(
            cube,
            place(Vec3::new(0.8, 0.8, -0.6), Vec3::new(0.6, 0.6, 0.1)),
            glow,
        );
    }
    if l.lights {
        b.point_light(
            Vec3::new(1.0, 2.0, 1.0),
            &PointLight {
                intensity_lumens: 2000.0,
                range: 20.0,
                ..PointLight::default()
            },
        );
        b.sun(
            Vec3::new(-0.4, -1.0, -0.2).normalize(),
            &DirectionalLight {
                illuminance_lux: 3.0,
                ..DirectionalLight::default()
            },
        );
    }
    if l.sky {
        b.environment(EnvMap::uniform([0.3, 0.4, 0.6], 1.0));
    }
    let eye = Vec3::new(2.5, 2.2, 3.5);
    let forward = (Vec3::new(0.0, 0.4, 0.0) - eye).normalize();
    let right = forward.cross(Vec3::Y).normalize();
    let world = Mat4::from_cols(
        right.extend(0.0),
        right.cross(forward).extend(0.0),
        (-forward).extend(0.0),
        eye.extend(1.0),
    );
    let camera = Camera {
        projection: Projection::Perspective {
            fov_y: 1.1,
            near: 0.1,
            far: 100.0,
        },
        // Exposed about 1 (as `lit_boxes`), so the image is in a useful range.
        exposure_ev100: (1.0f32 / 1.2).log2(),
        ..Camera::default()
    };
    b.camera(world, &camera);
    b.build().unwrap()
}

fn draw(backend: &Backend, scene: &Scene, s: &Settings) -> HdrImage {
    concordia_pathtrace::render(scene, s, backend).unwrap()
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() <= 1e-4 * a.abs().max(b.abs()) + 1e-6
}

/// Lit only by the lights: the full image is the indirect image plus the one-bounce image (the
/// lights at the first surface, and the background), pixel for pixel.
#[test]
fn indirect_light_leaves_out_the_lights_at_the_first_surface() {
    let scene = room(&Lighting {
        lights: true,
        sky: false,
        glow: false,
    });
    for (name, backend) in backends() {
        let full = draw(&backend, &scene, &settings(8, LightPaths::All));
        let direct = draw(&backend, &scene, &settings(1, LightPaths::All));
        let indirect = draw(&backend, &scene, &settings(8, LightPaths::Indirect));
        let bounced: f32 = indirect.pixels.iter().flatten().sum();
        assert!(bounced > 0.01, "{name}: light bounces ({bounced})");
        for (k, ((f, d), i)) in full
            .pixels
            .iter()
            .zip(&direct.pixels)
            .zip(&indirect.pixels)
            .enumerate()
        {
            for c in 0..3 {
                assert!(
                    close(f[c], d[c] + i[c]),
                    "{name}: pixel {k} channel {c}: full {} = direct {} + indirect {}",
                    f[c],
                    d[c],
                    i[c]
                );
            }
        }
    }
}

/// Lit by the sky and a glowing panel: where the camera sees the floor or the box, indirect light
/// is all of it (their light came from the sky and the panel); where it sees the panel, it lacks
/// the panel's own glow and nothing more; where it sees nothing, it is black.
#[test]
fn indirect_light_keeps_the_sky_and_emitters_lighting_the_first_surface() {
    let scene = room(&Lighting {
        lights: false,
        sky: true,
        glow: true,
    });
    let glow = 20.0 * scene.camera.exposure;
    for (name, backend) in backends() {
        let full = draw(&backend, &scene, &settings(8, LightPaths::All));
        let indirect = draw(&backend, &scene, &settings(8, LightPaths::Indirect));
        let (mut lit, mut panel, mut sky) = (0, 0, 0);
        for (k, (f, i)) in full.pixels.iter().zip(&indirect.pixels).enumerate() {
            let lacking: Vec<f32> = (0..3).map(|c| f[c] - i[c]).collect();
            if i == &[0.0; 3] {
                sky += 1;
                assert!(
                    f[2] > f[0] && f[0] > 0.0,
                    "{name}: pixel {k} sees the sky: {f:?}"
                );
            } else if (0..3).all(|c| close(f[c], i[c])) {
                lit += 1;
            } else {
                panel += 1;
                // A pixel's samples see the panel or something lit, so it lacks up to the glow.
                for d in lacking {
                    assert!(
                        d > 0.0 && d <= glow * 1.0001,
                        "{name}: pixel {k} lacks {d} of glow {glow}"
                    );
                }
            }
        }
        assert!(
            panel > 4 && sky > 4 && lit > 100,
            "{name}: {panel} panel, {sky} sky, {lit} lit"
        );
    }
}
