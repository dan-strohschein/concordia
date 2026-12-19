//! The environment lighting controls on the GPU (M21 21.44): ambient light separate from the sky
//! (Unreal's Sky Light intensity, tint and source), a solid background colour, how much height
//! fog reaches the sky, soft directional shadows (Source Angle / Soft Source Radius) and cascade
//! blending on the cascaded path; their defaults leave frames as they were. Statistics only, no goldens. Skips without
//! a GPU unless CONCORDIA_REQUIRE_GPU=1.

mod common;

use common::{M1, Scene, pixel, renderer};
use concordia_assets::AssetRef;
use concordia_core::math::{EulerRot, Quat, Vec3};
use concordia_render::shadow::CascadeSettings;
use concordia_render::vsm::ShadowTechnique;
use concordia_render::{
    AmbientLight, AmbientSource, Camera, DirectionalLight, Environment, HeightFog, Image, Msaa,
    Projection, Renderer, Tonemap,
};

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

/// A rough white sphere lit only by `env`, the camera looking at it with sky above and around.
fn sphere_scene(env: Environment) -> Scene {
    let mut s = Scene::new();
    let white = s.material(
        "white",
        M1 {
            base_color: [0.8, 0.8, 0.8, 1.0],
            metallic: 0.0,
            roughness: 1.0,
            ..M1::default()
        },
    );
    s.mesh(
        "sphere",
        white,
        Vec3::ZERO,
        Quat::IDENTITY,
        Vec3::splat(2.0),
    );
    let id = s.entity(Vec3::ZERO, Quat::IDENTITY, Vec3::ONE);
    s.world.insert(id, env).unwrap();
    s.camera(Vec3::new(0.0, 0.0, 6.0), Vec3::ZERO, camera());
    s
}

const SIZE: u32 = 64;

/// The ambient tests' sky (nits): bright enough that the sphere's ambient light is mid-range.
const SKY: f32 = 8.0;

/// An 8-bit sRGB code as linear light.
fn linear(code: u8) -> f32 {
    let c = f32::from(code) / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn centre(image: &Image) -> [u8; 4] {
    pixel(image, SIZE / 2, SIZE / 2)
}

fn corner(image: &Image) -> [u8; 4] {
    pixel(image, 2, 2)
}

#[test]
fn default_ambient_and_explicit_sky_ambient_match_byte_for_byte() {
    let Some(mut r) = renderer() else { return };
    let plain = sphere_scene(white_sky(0.5)).render(&mut r, SIZE, SIZE);
    let explicit = Environment {
        ambient: AmbientLight {
            source: AmbientSource::Sky,
            intensity: Some(0.5),
            sky_contribution: 1.0,
            ..AmbientLight::default()
        },
        ..white_sky(0.5)
    };
    let same = sphere_scene(explicit).render(&mut r, SIZE, SIZE);
    assert_eq!(plain.rgba, same.rgba, "the sky's light, untouched");
    let fogless = HeightFog {
        density: 0.0,
        volumetric: true,
        ..HeightFog::default()
    };
    let mut s = sphere_scene(white_sky(0.5));
    let id = s.world.spawn(&mut s.ids).unwrap();
    s.world.insert(id, fogless).unwrap();
    assert_eq!(
        s.render(&mut r, SIZE, SIZE).rgba,
        plain.rgba,
        "empty height fog changes nothing"
    );
}

#[test]
fn ambient_light_is_set_apart_from_the_sky() {
    let Some(mut r) = renderer() else { return };
    let sky = sphere_scene(white_sky(SKY)).render(&mut r, SIZE, SIZE);
    let lit = centre(&sky);
    assert!(
        lit[0] > 60 && lit[0] < 200,
        "the sky lights the sphere: {lit:?}"
    );

    let disabled = Environment {
        ambient: AmbientLight {
            source: AmbientSource::Disabled,
            ..AmbientLight::default()
        },
        ..white_sky(SKY)
    };
    let dark = sphere_scene(disabled).render(&mut r, SIZE, SIZE);
    // Only the rough sphere's reflection of the sky is left (diffuse ambient off).
    assert!(
        linear(centre(&dark)[0]) < 0.4 * linear(lit[0]),
        "no ambient light: {:?} vs {lit:?}",
        centre(&dark)
    );
    assert_eq!(corner(&dark), corner(&sky), "the sky itself is unchanged");

    let red = Environment {
        ambient: AmbientLight {
            source: AmbientSource::Color,
            color: [1.0, 0.0, 0.0],
            ..AmbientLight::default()
        },
        ..white_sky(SKY)
    };
    let tinted = centre(&sphere_scene(red).render(&mut r, SIZE, SIZE));
    assert!(
        tinted[0] > 60 && tinted[1] < tinted[0] / 2,
        "a flat red ambient: {tinted:?}"
    );

    let brighter = Environment {
        ambient: AmbientLight {
            intensity: Some(2.0 * SKY),
            ..AmbientLight::default()
        },
        ..white_sky(SKY)
    };
    let image = sphere_scene(brighter).render(&mut r, SIZE, SIZE);
    assert!(
        centre(&image)[0] > lit[0] + 20,
        "its own intensity: {:?} vs {lit:?}",
        centre(&image)
    );
    assert_eq!(
        corner(&image),
        corner(&sky),
        "the sky's brightness is its own"
    );
}

#[test]
fn a_background_colour_replaces_the_sky_behind_the_scene() {
    let Some(mut r) = renderer() else { return };
    let env = Environment {
        background: Some([0.0, 0.2, 0.6]),
        ..white_sky(1.0)
    };
    let image = sphere_scene(env).render(&mut r, SIZE, SIZE);
    let bg = corner(&image);
    assert!(bg[0] < 10 && bg[2] > 150, "a blue background: {bg:?}");
    let plain = sphere_scene(white_sky(1.0)).render(&mut r, SIZE, SIZE);
    assert_eq!(
        centre(&image),
        centre(&plain),
        "the sky still lights the scene"
    );
}

#[test]
fn height_fog_reaches_the_sky_by_its_sky_affect() {
    let Some(mut r) = renderer() else { return };
    let fogged = |affect: f32, r: &mut Renderer| {
        let mut s = sphere_scene(Environment {
            background: Some([0.0, 0.0, 0.5]),
            ..white_sky(1.0)
        });
        let id = s.world.spawn(&mut s.ids).unwrap();
        let fog = HeightFog {
            density: 0.5,
            height_falloff: 0.0,
            inscattering_color: [1.0, 0.0, 0.0],
            intensity: 0.5,
            sky_affect: affect,
            ..HeightFog::default()
        };
        s.world.insert(id, fog).unwrap();
        corner(&s.render(r, SIZE, SIZE))
    };
    let (none, half, full) = (
        fogged(0.0, &mut r),
        fogged(0.5, &mut r),
        fogged(1.0, &mut r),
    );
    assert!(none[0] < 10 && none[2] > 150, "no fog on the sky: {none:?}");
    assert!(
        full[0] > 150 && full[2] < 10,
        "the sky is all fog: {full:?}"
    );
    assert!(
        half[0] > none[0] + 60 && half[2] > full[2] + 60,
        "half of each: {half:?}"
    );
}

fn iso() -> Quat {
    Quat::from_euler(
        EulerRot::YXZ,
        std::f32::consts::FRAC_PI_4,
        -35.264f32.to_radians(),
        0.0,
    )
}

/// A grey floor with a tall thin post, a sun along `sun` with `shadows` and `angular_radius`,
/// seen from an iso camera.
fn shadow_scene(shadows: CascadeSettings, angular_radius: f32) -> Scene {
    let mut s = Scene::new();
    let grey = s.material(
        "grey",
        M1 {
            base_color: [0.7, 0.7, 0.7, 1.0],
            metallic: 0.0,
            roughness: 0.9,
            ..M1::default()
        },
    );
    s.mesh(
        "plane",
        grey.clone(),
        Vec3::ZERO,
        Quat::IDENTITY,
        Vec3::splat(60.0),
    );
    s.mesh(
        "cube",
        grey,
        Vec3::new(0.0, 2.0, 0.0),
        Quat::IDENTITY,
        Vec3::new(0.6, 4.0, 0.6),
    );
    let id = s.entity(
        Vec3::ZERO,
        Quat::from_rotation_arc(Vec3::NEG_Z, Vec3::new(0.7, -1.0, -0.7).normalize()),
        Vec3::ONE,
    );
    s.world
        .insert(
            id,
            DirectionalLight {
                color: [1.0; 3],
                illuminance_lux: 100_000.0,
                shadows: Some(shadows),
                angular_radius,
                scales: Default::default(),
            },
        )
        .unwrap();
    let camera = Camera {
        projection: Projection::Orthographic {
            height: 16.0,
            near: 0.1,
            far: 100.0,
        },
        msaa: Msaa::Off,
        tonemap: Tonemap::Linear,
        ..Camera::reference()
    };
    let id = s.entity(iso() * Vec3::new(0.0, 0.0, 40.0), iso(), Vec3::ONE);
    s.world.insert(id, camera).unwrap();
    s
}

fn cascades() -> CascadeSettings {
    CascadeSettings {
        cascades: 3,
        resolution: 1024,
        ..CascadeSettings::default()
    }
}

#[test]
fn soft_shadows_widen_with_the_suns_angular_size_and_softness() {
    let Some(mut r) = renderer() else { return };
    r.set_shadows(ShadowTechnique::csm);
    let hard = shadow_scene(cascades(), 0.0).render(&mut r, 256, 256);
    let floor = pixel(&hard, 8, 248)[0];
    let explicit = CascadeSettings {
        softness: 1.0,
        transition: 0.0,
        ..cascades()
    };
    let same = shadow_scene(explicit, 0.0).render(&mut r, 256, 256);
    assert_eq!(same.rgba, hard.rgba, "the defaults keep the PCF path");

    let wide = shadow_scene(cascades(), 0.03).render(&mut r, 256, 256);
    let blurred = CascadeSettings {
        softness: 4.0,
        ..cascades()
    };
    let blur = shadow_scene(blurred, 0.0).render(&mut r, 256, 256);
    for (name, image) in [("hard", &hard), ("wide", &wide), ("blur", &blur)] {
        common::screenshot("21.44", name, image);
    }
    // The shadow's edge (not the post's grey faces, which every image shares) changes.
    let changed = |i: &Image| {
        i.rgba
            .as_chunks::<4>()
            .0
            .iter()
            .zip(hard.rgba.as_chunks::<4>().0)
            .filter(|(a, b)| a[0].abs_diff(b[0]) > 10)
            .count()
    };
    assert!(
        changed(&wide) > 60,
        "a wide sun softens the shadow's edge: {} pixels changed",
        changed(&wide)
    );
    assert!(
        changed(&blur) > 60,
        "softness widens the filter: {} pixels changed",
        changed(&blur)
    );
    let darker = |i: &Image| {
        i.rgba
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[0] + 20 < floor)
            .count()
    };
    assert!(darker(&wide) > 200, "the shadow is still there");
}

#[test]
fn cascades_blend_across_their_transition_band() {
    let Some(mut r) = renderer() else { return };
    r.set_shadows(ShadowTechnique::csm);
    let hard = shadow_scene(cascades(), 0.0).render(&mut r, 256, 256);
    let blended = CascadeSettings {
        transition: 0.3,
        ..cascades()
    };
    let soft = shadow_scene(blended, 0.0).render(&mut r, 256, 256);
    let floor = pixel(&hard, 8, 248)[0];
    let darker = |i: &Image| {
        i.rgba
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[0] + 20 < floor)
            .count()
    };
    let (a, b) = (darker(&hard), darker(&soft));
    assert!(
        b * 10 > a * 9 && b * 10 < a * 11,
        "blending keeps the shadow: {b} vs {a} pixels"
    );
    let split = CascadeSettings {
        distribution: Some(concordia_render::shadow::CascadeDistribution::Fractions(
            vec![0.05, 0.1],
        )),
        ..cascades()
    };
    let near = shadow_scene(split, 0.0).render(&mut r, 256, 256);
    assert!(darker(&near) > 200, "custom splits still cover the caster");
}
