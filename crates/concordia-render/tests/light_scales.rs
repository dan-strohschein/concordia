//! Per-light strengths and a material's own fog on the GPU (M21 21.78): a local light's falloff
//! exponent (Godot's attenuation), each light's specular share (Unreal's Specular Scale, Godot's
//! `light_specular`) and volumetric share (Volumetric Scattering Intensity, Godot's
//! `light_volumetric_fog_energy`), and the `pixel.fog` drive (Godot's `FOG`; Unreal's Apply
//! Fogging off with the haze in the material). GPU cases skip without a device.

mod common;

use common::{M1, Scene, pixel, renderer, unlit};
use concordia_assets::read_material;
use concordia_core::math::{Quat, Vec3};
use concordia_render::{
    Camera, DirectionalLight, Fog, HeightFog, Image, LightScales, Msaa, PointLight, Projection,
    Tonemap,
};

const SIZE: u32 = 64;
/// The top-down camera's view height in metres (8 pixels a metre).
const VIEW: f32 = 8.0;

/// Exposure 1, displayed linearly.
fn camera(projection: Projection) -> Camera {
    Camera {
        projection,
        msaa: Msaa::Off,
        exposure_ev100: (1.0f32 / 1.2).log2(),
        tonemap: Tonemap::Linear,
        ..Camera::reference()
    }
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

/// A floor of `floor` at y = 0 seen straight down by an orthographic camera `VIEW` metres across.
fn floor_scene(floor: M1) -> Scene {
    let mut s = Scene::new();
    let m = s.material("floor", floor);
    s.mesh(
        "cube",
        m,
        Vec3::new(0.0, -0.1, 0.0),
        Quat::IDENTITY,
        Vec3::new(40.0, 0.2, 40.0),
    );
    let ortho = Projection::Orthographic {
        height: VIEW,
        near: 0.1,
        far: 50.0,
    };
    s.camera(
        Vec3::new(0.0, 10.0, 0.0),
        Vec3::new(0.0, 0.0, -1e-4),
        camera(ortho),
    );
    s
}

/// `floor_scene` lit by `light` 1 m above the floor's centre.
fn lamp_scene(floor: M1, light: PointLight) -> Scene {
    let mut s = floor_scene(floor);
    let lamp = s.entity(Vec3::new(0.0, 1.0, 0.0), Quat::IDENTITY, Vec3::ONE);
    s.world.insert(lamp, light).unwrap();
    s
}

fn matte() -> M1 {
    M1 {
        base_color: [0.7, 0.7, 0.7, 1.0],
        metallic: 0.0,
        roughness: 1.0,
        ..M1::default()
    }
}

fn mirror_ish() -> M1 {
    M1 {
        base_color: [0.9, 0.9, 0.9, 1.0],
        metallic: 1.0,
        roughness: 0.35,
        ..M1::default()
    }
}

fn lamp(lumens: f32, falloff_exponent: f32, specular: f32) -> PointLight {
    PointLight {
        intensity_lumens: lumens,
        range: 20.0,
        falloff_exponent,
        scales: LightScales {
            specular,
            ..LightScales::default()
        },
        ..PointLight::default()
    }
}

/// The falloff exponent changes brightness by distance^-n: straight under the lamp (1 m) every
/// exponent agrees; at distance d the inverse-square floor is d² darker than the even (0) one.
#[test]
fn the_falloff_exponent_shapes_a_point_lights_reach() {
    let Some(mut r) = renderer() else { return };
    let square = lamp_scene(matte(), lamp(30.0, 2.0, 1.0)).render(&mut r, SIZE, SIZE);
    let even = lamp_scene(matte(), lamp(30.0, 0.0, 1.0)).render(&mut r, SIZE, SIZE);
    let (c, e) = (SIZE / 2, SIZE / 2 + 18);
    let (sq0, ev0) = (linear(&square, c, c).x, linear(&even, c, c).x);
    assert!(sq0 > 0.05, "the lamp lights the floor: {sq0}");
    assert!(
        (sq0 - ev0).abs() < 0.02 * sq0 + 0.01,
        "1 m away: {sq0} vs {ev0}"
    );
    // The pixel's floor point, x metres from under the lamp.
    let x = ((e as f32 + 0.5) - SIZE as f32 / 2.0) * VIEW / SIZE as f32;
    let d2 = 1.0 + x * x;
    let (sq, ev) = (linear(&square, e, c).x, linear(&even, e, c).x);
    let ratio = ev / sq;
    assert!(
        (ratio - d2).abs() < 0.2 * d2,
        "at {:.2} m the even falloff is d² = {d2:.2} brighter: {ev} / {sq} = {ratio:.2}",
        d2.sqrt()
    );
}

/// A metal floor reflects a lamp above it only specularly: its specular share scales that
/// highlight linearly, and 0 leaves the floor dark.
#[test]
fn a_lights_specular_scale_scales_its_highlight() {
    let Some(mut r) = renderer() else { return };
    let c = SIZE / 2;
    let at = |r: &mut _, specular: f32| {
        let image = lamp_scene(mirror_ish(), lamp(2.0, 2.0, specular)).render(r, SIZE, SIZE);
        linear(&image, c, c).x
    };
    // A metal's highlight is sharp: the lamp is dim (2 lm) so it stays below white.
    let (full, half, none) = (at(&mut r, 1.0), at(&mut r, 0.5), at(&mut r, 0.0));
    assert!(full < 0.95, "the highlight isn't clipped: {full}");
    assert!(full > 0.1, "the highlight shows: {full}");
    assert!(
        (half - full * 0.5).abs() < 0.03 * full + 0.01,
        "half: {half} vs {full}"
    );
    assert!(none < 0.005, "no specular, no light on metal: {none}");
}

/// The sun's specular share does the same.
#[test]
fn the_suns_specular_scale_scales_its_highlight() {
    let Some(mut r) = renderer() else { return };
    let c = SIZE / 2;
    let at = |r: &mut _, specular: f32| {
        let mut s = floor_scene(mirror_ish());
        let sun = s.entity(
            Vec3::ZERO,
            Quat::from_rotation_arc(Vec3::NEG_Z, Vec3::NEG_Y),
            Vec3::ONE,
        );
        let light = DirectionalLight {
            illuminance_lux: 2.0,
            scales: LightScales {
                specular,
                ..LightScales::default()
            },
            ..DirectionalLight::default()
        };
        s.world.insert(sun, light).unwrap();
        linear(&s.render(r, SIZE, SIZE), c, c).x
    };
    let (full, none) = (at(&mut r, 1.0), at(&mut r, 0.0));
    assert!(full > 0.05, "the sun's highlight shows: {full}");
    assert!(none < 0.005, "no specular: {none}");
}

/// A lamp in front of a black wall in froxel fog: its halo is its volumetric share's.
fn halo_scene(volumetric: f32, lumens: f32) -> Scene {
    let mut s = Scene::new();
    let black = s.material("wall", unlit([0.0, 0.0, 0.0, 1.0]));
    s.mesh(
        "cube",
        black,
        Vec3::new(0.0, 0.0, -12.5),
        Quat::IDENTITY,
        Vec3::new(80.0, 80.0, 1.0),
    );
    let perspective = Projection::Perspective {
        fov_y: 0.8,
        near: 0.1,
        far: 100.0,
    };
    s.camera(
        Vec3::new(0.0, 1.0, 0.0),
        Vec3::new(0.0, 1.0, -1.0),
        camera(perspective),
    );
    let lamp = s.entity(Vec3::new(0.0, 1.0, -5.0), Quat::IDENTITY, Vec3::ONE);
    let light = PointLight {
        intensity_lumens: lumens,
        range: 8.0,
        scales: LightScales {
            volumetric,
            ..LightScales::default()
        },
        ..PointLight::default()
    };
    s.world.insert(lamp, light).unwrap();
    let fog = s.world.spawn(&mut s.ids).unwrap();
    let medium = Fog {
        density: 0.12,
        albedo: [0.9, 0.9, 0.9],
        anisotropy: 0.3,
        height_falloff: 0.0,
        base_height: 0.0,
        ambient_scale: 1.0,
    };
    s.world.insert(fog, medium).unwrap();
    s
}

/// A light's volumetric share scales the light it scatters in the fog: at 0 its halo is gone,
/// the image matching one without the lamp.
#[test]
fn a_lights_volumetric_scale_scales_its_fog_halo() {
    let Some(mut r) = renderer() else { return };
    let c = SIZE / 2;
    let full = halo_scene(1.0, 60.0).render(&mut r, SIZE, SIZE);
    let none = halo_scene(0.0, 60.0).render(&mut r, SIZE, SIZE);
    let dark = halo_scene(1.0, 0.0).render(&mut r, SIZE, SIZE);
    let (f, n, d) = (
        linear(&full, c, c),
        linear(&none, c, c),
        linear(&dark, c, c),
    );
    assert!(f.x > d.x + 0.02, "the lamp's halo shows: {f} vs {d}");
    assert!(
        (n - d).abs().max_element() < 0.004,
        "no volumetric share, no halo: {n} vs {d}"
    );
}

/// An unlit `colour` sphere whose material gives its own fog `fog` (rgb, amount).
fn own_fog_scene(fog: Option<[f32; 4]>, scene_fog: bool) -> Scene {
    let mut s = Scene::new();
    let drive = fog.map_or(String::new(), |[r, g, b, a]| {
        format!(
            r#"shader: (
                nodes: {{ "f": (op: "const.color", inputs: {{"value": Value(Vec4(({r:?}, {g:?}, {b:?}, {a:?})))}}) }},
                drives: {{ "pixel.fog": Link("f", "out") }},
            ),"#
        )
    });
    let material = read_material(&format!(
        r#"(
            nodes: {{ "surface": Slab((base_color: (0.8, 0.2, 0.1, 1.0))) }},
            root: "surface",
            unlit: true,
            {drive}
        )"#
    ))
    .expect("an unlit material");
    let m = s.material("sphere", material);
    s.mesh("sphere", m, Vec3::ZERO, Quat::IDENTITY, Vec3::splat(2.0));
    if scene_fog {
        let id = s.entity(Vec3::ZERO, Quat::IDENTITY, Vec3::ONE);
        let fog = HeightFog {
            density: 0.4,
            height_falloff: 0.01,
            inscattering_color: [0.1, 0.9, 0.2],
            ..HeightFog::default()
        };
        s.world.insert(id, fog).unwrap();
    }
    let perspective = Projection::Perspective {
        fov_y: 0.8,
        near: 0.1,
        far: 100.0,
    };
    s.camera(Vec3::new(0.0, 0.0, 6.0), Vec3::ZERO, camera(perspective));
    s
}

/// A material's own fog replaces the scene's on its surface: its colour blended over its amount
/// of the pixel, whatever height fog surrounds it.
#[test]
fn a_materials_own_fog_replaces_the_scenes() {
    let Some(mut r) = renderer() else { return };
    let c = SIZE / 2;
    let plain = linear(&own_fog_scene(None, false).render(&mut r, SIZE, SIZE), c, c);
    let hazed = linear(&own_fog_scene(None, true).render(&mut r, SIZE, SIZE), c, c);
    assert!(
        (hazed - plain).abs().max_element() > 0.05,
        "the scene's fog shows"
    );
    let fog = [0.2, 0.4, 0.6, 0.5];
    for scene_fog in [false, true] {
        let own = linear(
            &own_fog_scene(Some(fog), scene_fog).render(&mut r, SIZE, SIZE),
            c,
            c,
        );
        let want = plain * 0.5 + Vec3::new(0.2, 0.4, 0.6) * 0.5;
        assert!(
            (own - want).abs().max_element() < 0.01,
            "scene fog {scene_fog}: {own} vs {want}"
        );
    }
}
