//! M21 21.99 on the GPU: Godot's ground fog, the sky-colour blend, the froxel volume's sky
//! affect, screen-space AO, the display adjustment and the eased spot cone, each measured against
//! its CPU reference (and today's frame where it is off). Statistics only, no goldens. Skips
//! without a GPU unless CONCORDIA_REQUIRE_GPU=1.

mod common;

use std::f32::consts::FRAC_PI_2;

use common::{M1, Scene, pixel, renderer};
use concordia_assets::AssetRef;
use concordia_core::math::{Quat, Vec3};
use concordia_render::fog::FogSettings;
use concordia_render::{
    AmbientLight, Camera, Environment, Fog, HeightFog, Image, Msaa, Projection, Renderer,
    SpotLight, Tonemap,
};
use concordia_render_types::{AmbientOcclusion, DisplayAdjustment, SpotCone, distance_window};

const SIZE: u32 = 64;

/// A uniform white sky of `intensity` nits (the built-in white texture).
fn white_sky(intensity: f32) -> Environment {
    Environment {
        map: AssetRef::Builtin {
            kind: "texture".into(),
            name: "white".into(),
        },
        intensity,
        skybox: true,
        material: None,
        background: None,
        ambient: AmbientLight::default(),
    }
}

/// Exposure 1, displayed linearly, no MSAA.
fn camera() -> Camera {
    Camera {
        msaa: Msaa::Off,
        exposure_ev100: (1.0f32 / 1.2).log2(),
        tonemap: Tonemap::Linear,
        ..Camera::reference()
    }
}

fn rough(s: &mut Scene, name: &str, albedo: f32) -> AssetRef {
    s.material(
        name,
        M1 {
            base_color: [albedo, albedo, albedo, 1.0],
            metallic: 0.0,
            roughness: 1.0,
            ..M1::default()
        },
    )
}

/// A rough grey sphere of radius 1 at the origin under a uniform sky, seen from +Z.
fn sphere_scene(sky: f32, camera: Camera) -> Scene {
    let mut s = Scene::new();
    let grey = rough(&mut s, "grey", 0.8);
    s.mesh("sphere", grey, Vec3::ZERO, Quat::IDENTITY, Vec3::splat(2.0));
    let id = s.entity(Vec3::ZERO, Quat::IDENTITY, Vec3::ONE);
    s.world.insert(id, white_sky(sky)).unwrap();
    s.camera(Vec3::new(0.0, 0.0, 6.0), Vec3::ZERO, camera);
    s
}

fn with(mut s: Scene, component: impl concordia_terra::Component) -> Scene {
    let id = s.world.spawn(&mut s.ids).unwrap();
    s.world.insert(id, component).unwrap();
    s
}

/// An 8-bit sRGB code as linear light.
fn linear(code: u8) -> f32 {
    let c = f32::from(code) / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn centre(image: &Image) -> [f32; 3] {
    let p = pixel(image, SIZE / 2, SIZE / 2);
    [linear(p[0]), linear(p[1]), linear(p[2])]
}

fn corner(image: &Image) -> [f32; 3] {
    let p = pixel(image, 2, 2);
    [linear(p[0]), linear(p[1]), linear(p[2])]
}

fn render(s: &mut Scene, r: &mut Renderer) -> Image {
    s.render(r, SIZE, SIZE)
}

/// The ground layer hides the sphere's front (y 0, 2 m under `fog_height` 2 at ρ 0.5) by
/// 1 − e^(−1) = 0.632 whatever its distance; the sky keeps no ground fog.
#[test]
fn ground_fog_hides_a_point_below_its_height_as_godot() {
    let Some(mut r) = renderer() else { return };
    let plain = render(&mut sphere_scene(0.4, camera()), &mut r);
    let fog = HeightFog {
        density: 0.0,
        height_falloff: 0.0,
        inscattering_color: [1.0, 0.0, 0.0],
        intensity: 0.5,
        ground_height: 2.0,
        ground_density: 0.5,
        ..HeightFog::default()
    };
    let fogged = render(&mut with(sphere_scene(0.4, camera()), fog), &mut r);
    let a = 1.0 - (-1.0f32).exp();
    let (p, f) = (centre(&plain), centre(&fogged));
    let want = [
        p[0] * (1.0 - a) + 0.5 * a,
        p[1] * (1.0 - a),
        p[2] * (1.0 - a),
    ];
    for c in 0..3 {
        assert!(
            (f[c] - want[c]).abs() < 0.02,
            "centre {f:?} vs {want:?} (plain {p:?})"
        );
    }
    assert_eq!(corner(&fogged), corner(&plain), "the sky has no ground");
}

/// `sky_color_blend` 1: the fog takes the sky's light along the view instead of its own red.
#[test]
fn sky_colour_blend_takes_the_skys_light() {
    let Some(mut r) = renderer() else { return };
    let fogged = |blend: f32, r: &mut Renderer| {
        let fog = HeightFog {
            density: 5.0,
            height_falloff: 0.0,
            inscattering_color: [1.0, 0.0, 0.0],
            intensity: 0.5,
            sky_color_blend: blend,
            ..HeightFog::default()
        };
        centre(&render(&mut with(sphere_scene(0.4, camera()), fog), r))
    };
    let (own, sky) = (fogged(0.0, &mut r), fogged(1.0, &mut r));
    assert!(own[0] > 0.45 && own[2] < 0.01, "the fog's own red: {own:?}");
    assert!(
        (sky[2] - 0.4).abs() < 0.04 && (sky[0] - sky[2]).abs() < 0.02,
        "the white sky's 0.4: {sky:?}"
    );
}

/// The froxel volume's sky affect: 0 leaves the sky as it is.
#[test]
fn volumetric_sky_affect_scales_the_volume_over_the_sky() {
    let Some(mut r) = renderer() else { return };
    let plain = corner(&render(&mut sphere_scene(0.4, camera()), &mut r));
    let fogged = |affect: f32, r: &mut Renderer| {
        let s = with(
            sphere_scene(0.4, camera()),
            Fog {
                density: 0.5,
                albedo: [0.0; 3],
                ..Fog::default()
            },
        );
        let h = HeightFog {
            density: 0.0,
            volumetric: true,
            volumetric_sky_affect: affect,
            ..HeightFog::default()
        };
        corner(&render(&mut with(s, h), r))
    };
    let (none, full) = (fogged(0.0, &mut r), fogged(1.0, &mut r));
    assert!(
        (none[2] - plain[2]).abs() < 0.01,
        "{none:?} vs the bare sky {plain:?}"
    );
    assert!(
        full[2] < plain[2] - 0.05,
        "the black volume dims the sky: {full:?}"
    );
}

/// The height fog's own froxel reach overrides the project's.
#[test]
fn the_environment_sets_the_froxel_reach() {
    let project = FogSettings::default();
    let fog = HeightFog {
        volumetric_distance: Some(96.0),
        ..HeightFog::default()
    };
    assert_eq!(project.for_world(Some(&fog)).max_distance, 96.0);
    assert_eq!(project.for_world(None).max_distance, project.max_distance);
    assert_eq!(
        project.for_world(Some(&HeightFog::default())).max_distance,
        project.max_distance
    );
}

/// A box standing on a floor under a uniform sky, seen from above at an angle: SSAO darkens the
/// floor at the box's foot and leaves open floor as it was.
#[test]
fn ssao_darkens_the_floor_at_a_walls_foot() {
    const EYE: Vec3 = Vec3::new(0.0, 6.0, 7.0);
    const TARGET: Vec3 = Vec3::new(0.0, 0.0, 1.0);
    let Some(mut r) = renderer() else { return };
    let scene = |ao: AmbientOcclusion| {
        let mut s = Scene::new();
        let floor = rough(&mut s, "floor", 0.8);
        s.mesh(
            "plane",
            floor,
            Vec3::ZERO,
            Quat::IDENTITY,
            Vec3::splat(20.0),
        );
        let block = rough(&mut s, "block", 0.8);
        s.mesh(
            "cube",
            block,
            Vec3::new(0.0, 1.0, 0.0),
            Quat::IDENTITY,
            Vec3::splat(2.0),
        );
        let id = s.entity(Vec3::ZERO, Quat::IDENTITY, Vec3::ONE);
        s.world.insert(id, white_sky(0.5)).unwrap();
        s.camera(
            EYE,
            TARGET,
            Camera {
                ambient_occlusion: ao,
                ..camera()
            },
        );
        s
    };
    let size = 128;
    let off = scene(AmbientOcclusion::default()).render(&mut r, size, size);
    let ao = AmbientOcclusion {
        intensity: 3.0,
        radius: 1.5,
        power: 2.0,
        horizon: 0.06,
    };
    let on = scene(ao).render(&mut r, size, size);
    // The floor just in front of the box's foot (projected: a search for the first row that
    // differs found the floor's own one-level gradient on Metal, M21 21.120), and floor far from it.
    let view = concordia_render::View {
        eye: EYE,
        target: TARGET,
        projection: camera().projection,
    };
    let [x_foot, y_foot] = view
        .project(Vec3::new(0.0, 0.0, 1.2), size as f32, size as f32)
        .expect("the foot is in view");
    let lum = |img: &Image, x: u32, y: u32| linear(pixel(img, x, y)[1]);
    let (x_foot, y_foot) = (x_foot as u32, y_foot as u32);
    let foot = (lum(&on, x_foot, y_foot), lum(&off, x_foot, y_foot));
    let open = (lum(&on, 4, size - 4), lum(&off, 4, size - 4));
    eprintln!("ssao foot {foot:?} at ({x_foot}, {y_foot}) open {open:?} (on, off)");
    assert!(
        (open.0 - open.1).abs() < 0.01,
        "open floor as it was: {open:?}"
    );
    assert!(foot.0 < foot.1 * 0.9, "the foot darkens: {foot:?}");
}

/// Godot's display adjustment after the tonemapper: the frame equals the CPU reference applied
/// to the unadjusted frame's display values.
#[test]
fn display_adjustment_follows_the_cpu_reference() {
    let Some(mut r) = renderer() else { return };
    let adjust = DisplayAdjustment {
        brightness: 1.05,
        contrast: 1.15,
        saturation: 1.1,
    };
    let plain = centre(&render(&mut sphere_scene(0.4, camera()), &mut r));
    let mut cam = camera();
    cam.grading.display = adjust;
    let adjusted = centre(&render(&mut sphere_scene(0.4, cam), &mut r));
    let want = adjust.apply(plain);
    for c in 0..3 {
        assert!(
            (adjusted[c] - want[c]).abs() < 0.01,
            "{adjusted:?} vs {want:?} (from {plain:?})"
        );
    }
    assert!(adjusted[0] != plain[0], "it changes the frame");
}

/// Godot's spot fades as 1 − t^e over its cone: a 15° spot 4 m over a floor, measured at 0.5 and
/// 0.9 of its angle against the axis, with the falloff and the cosine divided out.
#[test]
fn eased_spot_cone_lights_the_floor_as_godot() {
    let Some(mut r) = renderer() else { return };
    let outer = 15f32.to_radians();
    let height = 4.0;
    let mut s = Scene::new();
    let floor = rough(&mut s, "floor", 0.8);
    s.mesh(
        "plane",
        floor,
        Vec3::ZERO,
        Quat::IDENTITY,
        Vec3::splat(20.0),
    );
    let spot = s.entity(
        Vec3::new(0.0, height, 0.0),
        Quat::from_rotation_x(-FRAC_PI_2),
        Vec3::ONE,
    );
    let light = SpotLight {
        intensity_lumens: 400.0,
        range: 20.0,
        inner_angle: 0.0,
        outer_angle: outer,
        angle_attenuation: Some(1.0),
        ..Default::default()
    };
    s.world.insert(spot, light).unwrap();
    // Straight down, orthographic: 3 m tall over 256 px.
    let span = 3.0;
    s.camera(
        Vec3::new(0.0, 10.0, 1e-4),
        Vec3::ZERO,
        Camera {
            projection: Projection::Orthographic {
                height: span,
                near: 0.1,
                far: 20.0,
            },
            ..camera()
        },
    );
    let size = 256;
    let image = s.render(&mut r, size, size);
    let at = |x: f32| {
        let px = (size as f32 / 2.0 + x / span * size as f32) as u32;
        linear(pixel(&image, px, size / 2)[1])
    };
    let geometry = |theta: f32| {
        let d = height / theta.cos();
        distance_window(d * d, 20.0) * theta.cos()
    };
    let axis = at(0.0);
    assert!(axis > 0.2 && axis < 0.95, "the axis is mid-range: {axis}");
    let godot = SpotCone::eased(outer, 1.0);
    for fraction in [0.5, 0.9] {
        let theta = outer * fraction;
        let measured = at(height * theta.tan()) / axis * geometry(0.0) / geometry(theta);
        let want = godot.attenuation(theta.cos());
        eprintln!("spot at {fraction}: {measured} (Godot {want})");
        assert!(
            (measured - want).abs() < 0.04,
            "{fraction}: {measured} vs {want}"
        );
    }
}
