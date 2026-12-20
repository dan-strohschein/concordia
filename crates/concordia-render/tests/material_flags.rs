//! Per-material fog and shadow receiving on the GPU (M21 21.48, ADR-0483; Unreal's "Apply
//! Fogging" and "Receives Shadows", Godot's `fog_disabled` and `shadows_disabled`). Pixel
//! comparisons only, no goldens. Skips without a GPU unless CONCORDIA_REQUIRE_GPU=1.
//! - Fog off: the sphere's centre under dense height fog matches, byte for byte, the same sphere
//!   with no fog at all, while a fogged material's differs.
//! - Shadows off: with a post shadowing the floor, every floor pixel the post darkens with the
//!   default material is, with `receive_shadows` off, exactly the post-free render's (the post's
//!   own pixels aside); casting is unchanged (the post still casts on the default floor).

mod common;

use common::{M1, Scene, pixel, renderer};
use concordia_assets::{AssetRef, Material};
use concordia_core::math::{EulerRot, Quat, Vec3};
use concordia_render::shadow::CascadeSettings;
use concordia_render::vsm::ShadowTechnique;
use concordia_render::{
    AmbientLight, Camera, DirectionalLight, Environment, HeightFog, Image, Msaa, Projection,
    Tonemap,
};

const SIZE: u32 = 64;

fn grey() -> M1 {
    M1 {
        base_color: [0.7, 0.7, 0.7, 1.0],
        metallic: 0.0,
        roughness: 0.9,
        ..M1::default()
    }
}

fn with(fog: bool, receive_shadows: bool) -> Material {
    let mut m: Material = grey().into();
    m.fog = fog;
    m.receive_shadows = receive_shadows;
    m
}

/// A sphere of `material` lit by a white sky, optionally in dense height fog.
fn fog_scene(material: Material, fogged: bool) -> Scene {
    let mut s = Scene::new();
    let m = s.material("sphere", material);
    s.mesh("sphere", m, Vec3::ZERO, Quat::IDENTITY, Vec3::splat(2.0));
    let id = s.entity(Vec3::ZERO, Quat::IDENTITY, Vec3::ONE);
    let env = Environment {
        map: AssetRef::Builtin {
            kind: "texture".into(),
            name: "white".into(),
        },
        intensity: 4.0,
        skybox: true,
        material: None,
        background: None,
        ambient: AmbientLight::default(),
    };
    s.world.insert(id, env).unwrap();
    if fogged {
        let fog = HeightFog {
            density: 0.4,
            height_falloff: 0.01,
            inscattering_color: [0.9, 0.2, 0.2],
            ..HeightFog::default()
        };
        s.world.insert(id, fog).unwrap();
    }
    let camera = Camera {
        msaa: Msaa::Off,
        tonemap: Tonemap::Linear,
        ..Camera::reference()
    };
    s.camera(Vec3::new(0.0, 0.0, 6.0), Vec3::ZERO, camera);
    s
}

#[test]
fn a_material_with_fog_off_is_drawn_as_if_there_were_no_fog() {
    let Some(mut r) = renderer() else { return };
    let centre = |image: &Image| pixel(image, SIZE / 2, SIZE / 2);
    let clear = fog_scene(with(true, true), false).render(&mut r, SIZE, SIZE);
    let fogged = fog_scene(with(true, true), true).render(&mut r, SIZE, SIZE);
    let fog_off = fog_scene(with(false, true), true).render(&mut r, SIZE, SIZE);
    assert_ne!(
        centre(&fogged),
        centre(&clear),
        "the fog shows on a default material"
    );
    assert_eq!(centre(&fog_off), centre(&clear), "fog off: as without fog");
    assert_ne!(
        pixel(&fog_off, 1, 1),
        pixel(&clear, 1, 1),
        "the sky behind is still fogged"
    );
}

/// A sphere of `material` exposed at 1 (linear), under a white sky of 1 and a sun of 2 lux from
/// the camera when asked.
fn sky_scene(material: Material, sky: bool, sun: bool) -> Scene {
    let mut s = Scene::new();
    let m = s.material("sphere", material);
    s.mesh("sphere", m, Vec3::ZERO, Quat::IDENTITY, Vec3::splat(2.0));
    if sky {
        let id = s.entity(Vec3::ZERO, Quat::IDENTITY, Vec3::ONE);
        let env = Environment {
            map: AssetRef::Builtin {
                kind: "texture".into(),
                name: "white".into(),
            },
            intensity: 1.0,
            skybox: false,
            material: None,
            background: None,
            ambient: AmbientLight::default(),
        };
        s.world.insert(id, env).unwrap();
    }
    if sun {
        s.sun(Vec3::new(0.0, 0.0, -1.0), 2.0);
    }
    let camera = Camera {
        msaa: Msaa::Off,
        tonemap: Tonemap::Linear,
        exposure_ev100: (1.0f32 / 1.2).log2(),
        ..Camera::reference()
    };
    s.camera(Vec3::new(0.0, 0.0, 6.0), Vec3::ZERO, camera);
    s
}

/// M21 21.85: Godot's `ambient_light_disabled` ("disable contribution from ambient light and
/// radiance map"): under a white sky alone the surface is black, where a default material shows
/// the sky (the gap before); the lights stay, so with a sun it is drawn as the sun-lit sphere
/// with no sky at all.
#[test]
fn a_material_with_ambient_off_takes_no_sky_light() {
    let Some(mut r) = renderer() else { return };
    let at = |image: &Image| pixel(image, SIZE / 2, SIZE / 2);
    let no_ambient = || {
        let mut m = with(true, true);
        m.ambient = false;
        m
    };
    let mut draw =
        |m: Material, sky: bool, sun: bool| sky_scene(m, sky, sun).render(&mut r, SIZE, SIZE);
    let lit = common::linear_pixel(&draw(with(true, true), true, false), SIZE / 2, SIZE / 2);
    let off = common::linear_pixel(&draw(no_ambient(), true, false), SIZE / 2, SIZE / 2);
    println!("under the sky alone: default {lit:?}, ambient off {off:?} (Godot: 0)");
    assert!(lit[0] > 0.03, "the sky lights a default material: {lit:?}");
    assert!(off[0] < 0.002, "ambient off: no sky light: {off:?}");
    let alone = draw(with(true, true), false, true);
    let off = draw(no_ambient(), true, true);
    assert_eq!(
        at(&off),
        at(&alone),
        "the sun still lights it, as with no sky"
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

/// A floor of `floor` with (optionally) a tall post of the default grey, a shadowing sun, seen
/// from an iso camera.
fn shadow_scene(floor: Material, post: bool) -> Scene {
    let mut s = Scene::new();
    let floor = s.material("floor", floor);
    let grey = s.material("post", grey());
    s.mesh(
        "plane",
        floor,
        Vec3::ZERO,
        Quat::IDENTITY,
        Vec3::splat(60.0),
    );
    if post {
        s.mesh(
            "cube",
            grey,
            Vec3::new(0.0, 2.0, 0.0),
            Quat::IDENTITY,
            Vec3::new(0.6, 4.0, 0.6),
        );
    }
    let id = s.entity(
        Vec3::ZERO,
        Quat::from_rotation_arc(Vec3::NEG_Z, Vec3::new(0.7, -1.0, -0.7).normalize()),
        Vec3::ONE,
    );
    let shadows = CascadeSettings {
        cascades: 3,
        resolution: 1024,
        ..CascadeSettings::default()
    };
    let sun = DirectionalLight {
        color: [1.0; 3],
        illuminance_lux: 100_000.0,
        shadows: Some(shadows),
        angular_radius: 0.0,
        scales: Default::default(),
    };
    s.world.insert(id, sun).unwrap();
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

#[test]
fn a_material_that_receives_no_shadows_is_lit_through_casters() {
    let Some(mut r) = renderer() else { return };
    for technique in [ShadowTechnique::csm, ShadowTechnique::vsm] {
        r.set_shadows(technique);
        let size = 128;
        let shadowed = shadow_scene(with(true, true), true).render(&mut r, size, size);
        let unshadowed = shadow_scene(with(true, false), true).render(&mut r, size, size);
        let bare = shadow_scene(with(true, false), false).render(&mut r, size, size);
        let mut shadow_pixels = 0;
        for (i, ((a, b), c)) in shadowed
            .rgba
            .chunks(4)
            .zip(unshadowed.rgba.chunks(4))
            .zip(bare.rgba.chunks(4))
            .enumerate()
        {
            if a == c {
                continue;
            }
            // Changed by the post: either the post itself (drawn alike) or its shadow, which a
            // floor receiving none doesn't show.
            assert!(
                a == b || b == c,
                "{technique:?} pixel {i}: {a:?} {b:?} {c:?}"
            );
            if a != b && b == c && a[0] < c[0] {
                shadow_pixels += 1;
            }
        }
        assert!(
            shadow_pixels > 100,
            "{technique:?}: the post's shadow covers {shadow_pixels} pixels"
        );
    }
}
