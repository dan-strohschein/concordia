//! Sky and fog materials on the GPU (M21 21.17): a Sky-domain material is drawn behind everything
//! as the CPU oracle evaluates it, and captured into the environment that lights the scene exactly
//! as an equirect map of the same radiance does, once per change of its inputs; a fog volume's
//! Fog-domain material adds its density to the froxel volume as a CPU march through it finds; a
//! negative density (M21 21.86; Godot's FogMaterial and fog-shader `DENSITY`) subtracts from the
//! world's fog and the other volumes, the sum clamped at zero, not each volume.
//! Skips without a GPU unless CONCORDIA_REQUIRE_GPU=1. Screenshots (`CONCORDIA_SCREENSHOTS=1`)
//! go to `target/m21/21.17/`.

mod common;

use common::{M1, Scene, pixel, renderer, screenshot};
use concordia_assets::{AssetRef, Material, TextureData, TextureFormat, read_material};
use concordia_core::math::{Quat, Vec3};
use concordia_material::{MaterialProgram, fog_point, sky_radiance, sky_texels};
use concordia_material_graph::SkyIn;
use concordia_render::fog::FogSettings;
use concordia_render::{
    Camera, Environment, Fog, FogShape, FogVolumeComponent, Msaa, Projection, Renderer, Tonemap,
};
use concordia_render_types::FogVolumePlacement;

const STEP: &str = "21.17";
const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/sky");
const W: u32 = 128;
const H: u32 = 96;
const FOV: f32 = 1.0;

fn fixture(name: &str) -> Material {
    read_material(&std::fs::read_to_string(format!("{FIXTURES}/{name}")).unwrap()).unwrap()
}

/// Exposure 1, linear tone mapping: pixels are radiance (sRGB-encoded, clamped to 1).
fn camera() -> Camera {
    Camera {
        projection: Projection::Perspective {
            fov_y: FOV,
            near: 0.05,
            far: 200.0,
        },
        msaa: Msaa::Off,
        exposure_ev100: (1.0f32 / 1.2).log2(),
        tonemap: Tonemap::Linear,
        clear: [0.0, 0.0, 0.0, 1.0],
        ..Camera::reference()
    }
}

/// The view ray through pixel (x, y)'s centre of a camera at the origin looking down −Z.
fn ray(x: u32, y: u32) -> Vec3 {
    let ndc_x = (x as f32 + 0.5) / W as f32 * 2.0 - 1.0;
    let ndc_y = 1.0 - (y as f32 + 0.5) / H as f32 * 2.0;
    let t = (FOV / 2.0).tan();
    Vec3::new(ndc_x * t * W as f32 / H as f32, ndc_y * t, -1.0).normalize()
}

fn srgb_to_linear(c: u8) -> f32 {
    let c = f32::from(c) / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// A scene under `sky` (drawn when `skybox`), the camera at the origin looking down −Z.
fn sky_scene(sky: Material, skybox: bool) -> (Scene, AssetRef) {
    let mut s = Scene::new();
    let r = s.material("sky", sky);
    let id = s.entity(Vec3::ZERO, Quat::IDENTITY, Vec3::ONE);
    s.world
        .insert(id, Environment::of_sky(r.clone(), 1.0, skybox))
        .unwrap();
    s.camera(Vec3::ZERO, Vec3::NEG_Z, camera());
    (s, r)
}

/// Toward the sun of [`sun_scene`] (inside the view, up and to the left).
fn toward_sun() -> Vec3 {
    Vec3::new(-0.2, 0.25, -1.0).normalize()
}

const SUN_LUX: f32 = 0.15;

#[test]
fn a_procedural_sky_matches_the_oracle() {
    let Some(mut r) = renderer() else { return };
    let material = fixture("procedural_sky.material.ron");
    let (mut s, _) = sky_scene(material.clone(), true);
    s.sun(-toward_sun(), SUN_LUX);
    let image = s.render(&mut r, W, H);
    screenshot(STEP, "procedural_sky", &image);
    let program = MaterialProgram::compile(&material).unwrap();
    let white = |_: usize, _: [f32; 2]| [1.0f32; 4];
    let mut worst = 0.0f32;
    let mut sun_seen = false;
    for y in (0..H).step_by(3) {
        for x in (0..W).step_by(3) {
            let input = SkyIn {
                eye: ray(x, y).to_array(),
                sun_direction: toward_sun().to_array(),
                sun_color: [SUN_LUX; 3],
                camera: [0.0; 3],
                time: 0.0,
            };
            let want = sky_radiance(&program, &input, &white);
            sun_seen |= want[0] > 0.8;
            let got = pixel(&image, x, y);
            for c in 0..3 {
                let err = (srgb_to_linear(got[c]) - want[c].min(1.0)).abs();
                worst = worst.max(err);
                assert!(
                    err < 0.02,
                    "({x}, {y}) channel {c}: got {got:?}, the oracle {want:?}"
                );
            }
        }
    }
    assert!(sun_seen, "the sun disc is in view");
    eprintln!("worst linear error against the oracle: {worst}");
}

/// Two spheres in `s`, rough and mirror-like, lit only by the environment `env` (not drawn).
fn spheres(mut s: Scene, env: Environment) -> Scene {
    let id = s.entity(Vec3::ZERO, Quat::IDENTITY, Vec3::ONE);
    s.world.insert(id, env).unwrap();
    let rough = s.material(
        "rough",
        M1 {
            base_color: [0.8; 4],
            metallic: 0.0,
            roughness: 0.9,
            ..M1::default()
        },
    );
    let shiny = s.material(
        "shiny",
        M1 {
            base_color: [0.95; 4],
            metallic: 1.0,
            roughness: 0.15,
            ..M1::default()
        },
    );
    s.mesh(
        "sphere",
        rough,
        Vec3::new(-1.2, 0.0, -5.0),
        Quat::IDENTITY,
        Vec3::splat(2.0),
    );
    s.mesh(
        "sphere",
        shiny,
        Vec3::new(1.2, 0.0, -5.0),
        Quat::IDENTITY,
        Vec3::splat(2.0),
    );
    s.camera(Vec3::ZERO, Vec3::new(0.0, 0.0, -5.0), camera());
    s
}

/// `texels` as an RGBA half-float texture.
fn panorama((w, h): (usize, usize), texels: &[[f32; 3]]) -> TextureData {
    let bytes = texels
        .iter()
        .flat_map(|t| [t[0], t[1], t[2], 1.0])
        .flat_map(|v| half::f16::from_f32(v).to_le_bytes())
        .collect();
    TextureData {
        width: w as u32,
        height: h as u32,
        format: TextureFormat::Rgba16Float,
        mips: vec![bytes],
    }
}

#[test]
fn image_based_lighting_from_a_sky_material_matches_its_captured_map() {
    let Some(mut r) = renderer() else { return };
    let material = fixture("procedural_sky.material.ron");
    let mut from_material = Scene::new();
    let sky = from_material.material("sky", material.clone());
    let mut from_material = spheres(from_material, Environment::of_sky(sky, 1.0, false));
    let lit = from_material.render(&mut r, W, H);
    screenshot(STEP, "ibl_from_sky_material", &lit);
    assert!(r.stats().sky_captured, "the readback waits for the capture");
    // The oracle: the material's panorama, as the capture takes it (no sun; a still sky).
    let program = MaterialProgram::compile(&material).unwrap();
    let still = SkyIn {
        eye: [0.0, 0.0, -1.0],
        sun_direction: [0.0, 1.0, 0.0],
        sun_color: [0.0; 3],
        camera: [0.0; 3],
        time: 0.0,
    };
    let size = (128, 64);
    let texels = sky_texels(&program, &still, &|_, _| [1.0; 4], size);
    let mut from_map = Scene::new();
    let map = from_map
        .assets
        .insert_texture("panorama", panorama(size, &texels));
    let env = Environment {
        map,
        intensity: 1.0,
        skybox: false,
        material: None,
        background: None,
        ambient: Default::default(),
    };
    let mut from_map = spheres(from_map, env);
    let mut r2 = renderer().unwrap();
    let mapped = from_map.render(&mut r2, W, H);
    screenshot(STEP, "ibl_from_map", &mapped);
    let lit_pixels = (0..W * H)
        .filter(|i| lit.rgba[*i as usize * 4..][..3].iter().any(|c| *c > 20))
        .count();
    assert!(
        lit_pixels > 1000,
        "the sky lights both spheres: {lit_pixels}"
    );
    let off = common::differing(&lit, &mapped, 2);
    assert!(
        off == 0,
        "{off} pixels differ by more than 2 from the map's lighting"
    );
}

/// Frames until `r` has captured: each frame's `sky_captured`.
fn captures(r: &mut Renderer, s: &mut Scene, frames: usize, step: f64) -> Vec<bool> {
    (0..frames)
        .map(|k| {
            s.world.insert_resource(concordia_terra::SimClock {
                time: k as f64 * step,
                ..concordia_terra::SimClock::new(concordia_core::time::TickRate::HZ_60)
            });
            s.render(r, 32, 32);
            r.stats().sky_captured
        })
        .collect()
}

#[test]
fn a_still_sky_is_captured_once_and_a_moving_one_at_a_bounded_rate() {
    let Some(mut r) = renderer() else { return };
    let (mut s, _) = sky_scene(fixture("procedural_sky.material.ron"), true);
    let sun = s.sun(-toward_sun(), SUN_LUX);
    let still = captures(&mut r, &mut s, 6, 0.1);
    assert_eq!(
        still,
        [true, false, false, false, false, false],
        "a still sky"
    );
    // Moving the sun is a new input: one more capture.
    s.world.despawn(sun).unwrap();
    s.sun(Vec3::new(0.3, -0.5, -0.8), SUN_LUX);
    let moved = captures(&mut r, &mut s, 3, 0.1);
    assert_eq!(moved.iter().filter(|c| **c).count(), 1, "{moved:?}");
    // A sky reading the time is captured every RECAPTURE period at most: 1.1 s in 0.1 s steps.
    let pulsing = read_material(
        r#"(
    nodes: { "sky": Slab(()) },
    root: "sky",
    domain: Sky,
    shader: (
        nodes: { "wave": (op: "input.time_sine", inputs: {"period": Value(Float(2.0))}) },
        drives: { "sky.emissive": Link("wave", "out") },
    ),
)"#,
    )
    .unwrap();
    let (mut moving, _) = sky_scene(pulsing, true);
    let mut r = renderer().unwrap();
    let frames = captures(&mut r, &mut moving, 12, 0.1);
    let count = frames.iter().filter(|c| **c).count();
    assert!((2..=3).contains(&count), "captures over 1.1 s: {frames:?}");
}

/// A uniform sky of 0.9 seen through a 4 m box of `fog_gradient` (density 0.4 × 0.2..1 along x)
/// centred 6 m ahead.
fn fog_scene() -> (Scene, Material, FogVolumePlacement) {
    let sky = read_material(
        r#"(nodes: { "sky": Slab((emissive: (0.9, 0.9, 0.9))) }, root: "sky", domain: Sky)"#,
    )
    .unwrap();
    let (mut s, _) = sky_scene(sky, true);
    let medium = fixture("fog_gradient.material.ron");
    let m = s.material("fog", medium.clone());
    let at = Vec3::new(0.0, 0.0, -6.0);
    let volume = FogVolumeComponent {
        material: m,
        shape: FogShape::Box,
        size: [4.0; 3],
        density: 0.4,
        edge_fade: 0.0,
    };
    let placement =
        FogVolumePlacement::new(concordia_core::math::Mat4::from_translation(at), &volume).unwrap();
    let id = s.entity(at, Quat::IDENTITY, Vec3::ONE);
    s.world.insert(id, volume).unwrap();
    (s, medium, placement)
}

/// The transmittance along `dir` from the origin through `placement`, marched on the CPU.
fn transmittance(program: &MaterialProgram, placement: &FogVolumePlacement, dir: Vec3) -> f32 {
    let dt = 0.002;
    let mut tau = 0.0;
    let mut t = dt / 2.0;
    while t < 20.0 {
        if let Some((input, fade)) = placement.shader_in(dir * t, Vec3::ZERO, 0.0) {
            let medium = fog_point(program, &input, &|_, _| [1.0; 4]);
            tau += placement.density * medium.density * fade * dt;
        }
        t += dt;
    }
    (-tau).exp()
}

#[test]
fn a_fog_volume_adds_its_material_density_as_a_cpu_march_finds() {
    let Some(mut r) = renderer() else { return };
    r.set_fog(FogSettings {
        enabled: true,
        grid: [64, 48, 160],
        max_distance: 12.0,
    })
    .unwrap();
    let (mut s, medium, placement) = fog_scene();
    let image = s.render(&mut r, W, H);
    screenshot(STEP, "fog_volume", &image);
    let program = MaterialProgram::compile(&medium).unwrap();
    // Pixels well inside the box's silhouette (its near face spans about ±0.5 of the view).
    let mut seen = Vec::new();
    for (x, y) in [(40, 48), (52, 40), (64, 48), (76, 56), (88, 48)] {
        let want = 0.9 * transmittance(&program, &placement, ray(x, y));
        let got = srgb_to_linear(pixel(&image, x, y)[1]);
        assert!(
            (got - want).abs() < 0.03,
            "({x}, {y}): {got} through the fog, the CPU march {want}"
        );
        seen.push(want);
    }
    assert!(seen[0] > seen[4] + 0.1, "denser toward +x: {seen:?}");
    let clear = srgb_to_linear(pixel(&image, 2, 2)[1]);
    assert!(
        (clear - 0.9).abs() < 0.02,
        "the sky outside the volume: {clear}"
    );
}

/// World fog (0.1 per metre, no scattering) over the uniform 0.9 sky, with a 4 m box 6 m ahead
/// whose medium is `medium` times `density` (no box when `None`); `world` switches the fog on.
fn subtract_scene(medium: &str, density: Option<f32>, world: bool) -> Scene {
    let sky = read_material(
        r#"(nodes: { "sky": Slab((emissive: (0.9, 0.9, 0.9))) }, root: "sky", domain: Sky)"#,
    )
    .unwrap();
    let (mut s, _) = sky_scene(sky, true);
    if world {
        let id = s.world.spawn(&mut s.ids).unwrap();
        let fog = Fog {
            density: 0.1,
            albedo: [0.0; 3],
            ..Fog::default()
        };
        s.world.insert(id, fog).unwrap();
    }
    if let Some(density) = density {
        let m = s.material("fog", read_material(medium).unwrap());
        let at = Vec3::new(0.0, 0.0, -6.0);
        let volume = FogVolumeComponent {
            material: m,
            shape: FogShape::Box,
            size: [4.0; 3],
            density,
            edge_fade: 0.0,
        };
        let id = s.entity(at, Quat::IDENTITY, Vec3::ONE);
        s.world.insert(id, volume).unwrap();
    }
    s
}

/// A plain medium (density 1, white).
const PLAIN_FOG: &str =
    r#"(nodes: { "m": Slab((base_color: (1.0, 1.0, 1.0, 1.0))) }, root: "m", domain: Fog)"#;
/// A fog shader writing `DENSITY = -1` everywhere (a Godot fog shader removing fog).
const NEGATIVE_FOG: &str = r#"(nodes: { "m": Slab((base_color: (1.0, 1.0, 1.0, 1.0))) }, root: "m",
    domain: Fog, shader: (nodes: {}, drives: { "fog.density": Value(Float(-1.0)) }))"#;

#[test]
fn a_negative_fog_volume_subtracts_from_the_world_fog_clamped_at_the_total() {
    let Some(mut r) = renderer() else { return };
    r.set_fog(FogSettings {
        enabled: true,
        grid: [64, 48, 160],
        max_distance: 12.0,
    })
    .unwrap();
    let (x, y) = (64, 48);
    let dir = ray(x, y);
    // Godot: inside the box the world's 0.1 /m is cancelled, so 4 m of it no longer dims the sky.
    let path = 4.0 / dir.z.abs();
    let want = (0.1 * path).exp();
    let shade = |r: &mut Renderer, medium: &str, density: Option<f32>, world: bool| {
        srgb_to_linear(
            pixel(
                &subtract_scene(medium, density, world).render(r, W, H),
                x,
                y,
            )[1],
        )
    };
    let fogged = shade(&mut r, PLAIN_FOG, None, true);
    let mut ratios = Vec::new();
    for (medium, density) in [
        (PLAIN_FOG, -0.1),
        (PLAIN_FOG, -0.3),
        (NEGATIVE_FOG, 0.1),
        (NEGATIVE_FOG, 0.3),
    ] {
        ratios.push(shade(&mut r, medium, Some(density), true) / fogged);
    }
    // Alone it removes nothing: the total is clamped at 0, the sky isn't brightened.
    let alone = shade(&mut r, PLAIN_FOG, Some(-0.3), false);
    eprintln!("gap: want ratio {want}, got {ratios:?}; alone {alone} (sky 0.9)");
    for (i, got) in ratios.iter().enumerate() {
        assert!(
            (got / want - 1.0).abs() < 0.04,
            "case {i}: the sky through the subtracted box is {got} × the fogged one, Godot {want}"
        );
    }
    assert!((alone - 0.9).abs() < 0.02, "a negative box alone: {alone}");
}
