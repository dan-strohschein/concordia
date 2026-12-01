//! Shadow-map ray tracing for sized local lights (M10 10.4, ADR-0222): `[render.vsm] soft_shadows =
//! "smrt"` marches rays toward points on the light through the stored depth; PCSS stays the
//! default and the low tier.

mod common;
use common::{M1, Scene, meshlet_renderers};
use concordia_core::math::{Quat, Vec3};
use concordia_render::vsm::{ShadowTechnique, SoftShadows, VsmSettings};
use concordia_render::{Camera, Image, Msaa, Renderer, ViewMode};

const SIZE: (u32, u32) = (320, 180);

fn grey() -> M1 {
    M1 {
        base_color: [0.6, 0.6, 0.6, 1.0],
        metallic: 0.0,
        roughness: 0.6,
        ..M1::default()
    }
}

/// `r` on virtual shadow maps with `settings`.
fn with_settings(r: &mut Renderer, settings: VsmSettings) {
    r.set_shadows(ShadowTechnique::vsm);
    r.set_vsm_settings(settings).unwrap();
}

/// SMRT with the default rays and steps.
fn smrt() -> VsmSettings {
    VsmSettings {
        soft_shadows: SoftShadows::smrt,
        ..VsmSettings::default()
    }
}

/// A sized point light (`radius`) at (−0.5, 1.5, 0) beside a 3 m wall at x = 1 (casting when
/// `wall_casts`), over a floor, seen straight down (orthographic, 8 m × 4.5 m centred on x = 2):
/// the floor behind the wall is hidden from every point of the light.
fn wall_scene(radius: f32, wall_casts: bool) -> Scene {
    wall_of(3.0, radius, wall_casts)
}

/// As [`wall_scene`] with a wall `height` m tall.
fn wall_of(height: f32, radius: f32, wall_casts: bool) -> Scene {
    let mut scene = Scene::new();
    let grey = scene.material("grey", grey());
    scene.mesh(
        "plane",
        grey.clone(),
        Vec3::ZERO,
        Quat::IDENTITY,
        Vec3::new(40.0, 1.0, 40.0),
    );
    let wall = scene.mesh(
        "cube",
        grey,
        Vec3::new(1.0, height / 2.0, 0.0),
        Quat::IDENTITY,
        Vec3::new(0.1, height, 6.0),
    );
    let mut r = scene
        .world
        .get::<concordia_assets::MeshRenderer>(wall)
        .unwrap()
        .clone();
    r.cast_shadows = wall_casts;
    scene.world.insert(wall, r).unwrap();
    let light = scene.entity(Vec3::new(-0.5, 1.5, 0.0), Quat::IDENTITY, Vec3::ONE);
    let point = concordia_render_types::PointLight {
        intensity_lumens: 1_000_000.0,
        range: 12.0,
        shadows: Some(Default::default()),
        source_radius: radius,
        ..Default::default()
    };
    scene.world.insert(light, point).unwrap();
    scene.camera(
        Vec3::new(2.0, 20.0, 0.001),
        Vec3::new(2.0, 0.0, 0.0),
        Camera {
            exposure_ev100: 12.0,
            msaa: Msaa::Off,
            projection: concordia_render::Projection::Orthographic {
                height: 4.5,
                near: 0.1,
                far: 100.0,
            },
            ..Camera::default()
        },
    );
    scene
}

/// The settled frame (the second: the first has no HZB history) of `scene`.
fn shot(r: &mut Renderer, mut scene: Scene) -> Image {
    scene.render_mode(r, SIZE.0, SIZE.1, ViewMode::lit);
    scene.render_mode(r, SIZE.0, SIZE.1, ViewMode::lit)
}

/// Pixels of the floor behind the wall, x 1.4–3.5 m and z −0.8–0.8 m: hidden from the whole light.
fn umbra() -> impl Iterator<Item = (u32, u32)> {
    let column = |x: f32| ((x - 2.0) / 8.0 * SIZE.0 as f32 + SIZE.0 as f32 / 2.0) as u32;
    let row = |z: f32| (z / 4.5 * SIZE.1 as f32 + SIZE.1 as f32 / 2.0) as u32;
    let (x0, x1, y0, y1) = (column(1.4), column(3.5), row(-0.8), row(0.8));
    (y0..y1).flat_map(move |y| (x0..x1).map(move |x| (x, y)))
}

/// Mean green of `image` over the umbra.
fn umbra_green(image: &Image) -> f64 {
    let (sum, n) = umbra().fold((0.0, 0u32), |(s, n), (x, y)| {
        (s + f64::from(common::pixel(image, x, y)[1]), n + 1)
    });
    sum / f64::from(n)
}

/// Where the whole sized light is hidden (the floor behind a tall wall), SMRT's image equals the
/// hard light's, pixel for pixel within a step: rays that pass beside an occluder light the
/// penumbra, never the umbra. A guard checks that the wall's shadow is there to keep.
#[test]
fn smrt_never_lights_what_a_hard_shadow_occludes_fully() {
    for mut r in meshlet_renderers() {
        with_settings(&mut r, smrt());
        let hard = shot(&mut r, wall_scene(0.0, true));
        let unshadowed = shot(&mut r, wall_scene(0.0, false));
        let soft = shot(&mut r, wall_scene(0.3, true));
        let (h, u) = (umbra_green(&hard), umbra_green(&unshadowed));
        assert!(u > h + 40.0, "the wall shadows the umbra: {h} vs {u}");
        let lit: Vec<(u32, u32, [u8; 4], [u8; 4])> = umbra()
            .map(|(x, y)| (x, y, common::pixel(&hard, x, y), common::pixel(&soft, x, y)))
            .filter(|(_, _, a, b)| a.iter().zip(b).any(|(p, q)| p.abs_diff(*q) > 1))
            .collect();
        assert!(
            lit.is_empty(),
            "SMRT lit {} umbra pixels, e.g. {:?}",
            lit.len(),
            &lit[..lit.len().min(4)]
        );
    }
}

/// SMRT softens a sized light's shadow: the wall's shadow edge from a 0.3 m sphere differs from the
/// hard light's in more than a few pixels.
#[test]
fn smrt_softens_a_sized_light_shadow() {
    for mut r in meshlet_renderers() {
        with_settings(&mut r, smrt());
        let hard = shot(&mut r, wall_scene(0.0, true));
        let soft = shot(&mut r, wall_scene(0.3, true));
        let differ = common::differing(&hard, &soft, 8);
        assert!(
            differ > 30,
            "SMRT softens the shadow: {differ} pixels changed"
        );
    }
}

/// PCSS stays the default and the low tier: the default settings and an explicit `pcss` (with SMRT's
/// ray counts changed, which PCSS ignores) give bit-identical images, and SMRT a different one.
#[test]
fn pcss_stays_the_low_tier() {
    assert_eq!(VsmSettings::default().soft_shadows, SoftShadows::pcss);
    for mut r in meshlet_renderers() {
        with_settings(&mut r, VsmSettings::default());
        let default = shot(&mut r, wall_scene(0.3, true));
        with_settings(
            &mut r,
            VsmSettings {
                soft_shadows: SoftShadows::pcss,
                smrt_rays: 3,
                smrt_steps: 5,
                ..VsmSettings::default()
            },
        );
        let pcss = shot(&mut r, wall_scene(0.3, true));
        assert_eq!(
            common::differing(&default, &pcss, 0),
            0,
            "PCSS is the default"
        );
        with_settings(&mut r, smrt());
        let smrt = shot(&mut r, wall_scene(0.3, true));
        assert!(
            common::differing(&pcss, &smrt, 0) > 0,
            "the setting reaches the shader"
        );
    }
}

/// Pixels of row z = 0 between `lit` and `dark` (the unshadowed and hard images) by more than a few
/// steps either way, where those two differ: the penumbra's width across the shadow's edge.
fn penumbra_width(soft: &Image, lit: &Image, dark: &Image) -> usize {
    let y = SIZE.1 / 2;
    (0..SIZE.0)
        .filter(|x| {
            let g = |i: &Image| i32::from(common::pixel(i, *x, y)[1]);
            let (s, l, d) = (g(soft), g(lit), g(dark));
            l - d > 20 && s > d + 6 && s < l - 6
        })
        .count()
}

/// PCSS's penumbra widens with a local light's radius (M4 4.7d, fixed in M10 10.4): behind a
/// 0.5 m wall a 0.4 m light's penumbra is at least twice a 0.1 m light's. Before the fix the
/// shader passed `(dist, texel, radius, range)` as a comma expression, so every term was the range
/// and the radius never reached the penumbra.
#[test]
fn pcss_penumbra_widens_with_the_local_lights_radius() {
    for mut r in meshlet_renderers() {
        with_settings(&mut r, VsmSettings::default());
        let dark = shot(&mut r, wall_of(0.5, 0.0, true));
        let lit = shot(&mut r, wall_of(0.5, 0.0, false));
        let small = penumbra_width(&shot(&mut r, wall_of(0.5, 0.1, true)), &lit, &dark);
        let large = penumbra_width(&shot(&mut r, wall_of(0.5, 0.4, true)), &lit, &dark);
        println!("PCSS penumbra: 0.1 m {small} px, 0.4 m {large} px");
        assert!(
            large >= 2 * small.max(3),
            "0.1 m: {small} px, 0.4 m: {large} px"
        );
    }
}
