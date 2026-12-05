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
    wall_with(Wall {
        height,
        radius,
        casts: wall_casts,
        ..Wall::default()
    })
}

/// The wall scene's knobs: the wall's height and whether it casts, the light's radius, height,
/// lumens and whether it is shadowed at all.
#[derive(Clone, Copy)]
struct Wall {
    height: f32,
    radius: f32,
    casts: bool,
    light_y: f32,
    lumens: f32,
    shadowed: bool,
}

impl Default for Wall {
    fn default() -> Self {
        Self {
            height: 3.0,
            radius: 0.0,
            casts: true,
            light_y: 1.5,
            lumens: 1_000_000.0,
            shadowed: true,
        }
    }
}

/// The light's centre in the wall scene.
fn light_at(w: Wall) -> Vec3 {
    Vec3::new(-0.5, w.light_y, 0.0)
}

/// The wall scene built from `w`.
fn wall_with(w: Wall) -> Scene {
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
        Vec3::new(1.0, w.height / 2.0, 0.0),
        Quat::IDENTITY,
        Vec3::new(0.1, w.height, 6.0),
    );
    let mut r = scene
        .world
        .get::<concordia_assets::MeshRenderer>(wall)
        .unwrap()
        .clone();
    r.cast_shadows = w.casts;
    scene.world.insert(wall, r).unwrap();
    let light = scene.entity(light_at(w), Quat::IDENTITY, Vec3::ONE);
    let point = concordia_render_types::PointLight {
        intensity_lumens: w.lumens,
        range: 12.0,
        shadows: w.shadowed.then(Default::default),
        source_radius: w.radius,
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
            ..Camera::reference()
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

/// SMRT with `rays` rays of `steps` steps.
fn smrt_with(rays: u8, steps: u8) -> VsmSettings {
    VsmSettings {
        smrt_rays: rays,
        smrt_steps: steps,
        ..smrt()
    }
}

/// Metres per pixel of the wall scene's camera (4.5 m over 180 rows).
const PIXEL_M: f64 = 4.5 / 180.0;

/// The floor point under pixel (`x`, `y`)'s centre.
fn floor_at(x: u32, y: u32) -> Vec3 {
    let along = |p: u32, n: u32| (f64::from(p) + 0.5 - f64::from(n) / 2.0) * PIXEL_M;
    Vec3::new(
        (2.0 + along(x, SIZE.0)) as f32,
        0.0,
        along(y, SIZE.1) as f32,
    )
}

/// The fraction of the wall scene's light (a disc of `w.radius` round its centre, as seen from
/// `p`) above the plane through `p` and the wall's top far edge (x = 1.05, y = `w.height`): the
/// unit disc's area above a chord, `(acos c − c √(1 − c²)) / π`.
fn analytic_fraction(p: Vec3, w: Wall) -> f64 {
    let d = |v: Vec3| [f64::from(v.x), f64::from(v.y), f64::from(v.z)];
    let sub = |a: [f64; 3], b: [f64; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let p = d(p);
    let edge = [1.05, f64::from(w.height), 0.0];
    // (edge − p) × z, then oriented toward the side above the edge.
    let e = sub(edge, p);
    let mut n = [e[1], -e[0], 0.0];
    let len = dot(n, n).sqrt();
    n = n.map(|c| c / len);
    if dot(n, sub([edge[0], edge[1] + 1.0, 0.0], p)) < 0.0 {
        n = n.map(|c| -c);
    }
    let to = sub(d(light_at(w)), p);
    let dist = dot(to, to).sqrt();
    let above = (dot(n, to) / dist).asin();
    let rho = (f64::from(w.radius) / dist).asin();
    let c = (-above / rho).clamp(-1.0, 1.0);
    (c.acos() - c * (1.0 - c * c).sqrt()) / std::f64::consts::PI
}

/// Images of the wall scene `w` with its light unshadowed and the wall not casting, at 0/32 …
/// 32/32 of its lumens: per pixel, what each fraction of the light looks like after exposure and
/// tone mapping.
fn calibration(r: &mut Renderer, w: Wall) -> Vec<Image> {
    (0..=32)
        .map(|j| {
            let level = Wall {
                casts: false,
                shadowed: false,
                lumens: w.lumens * j as f32 / 32.0,
                ..w
            };
            shot(r, wall_with(level))
        })
        .collect()
}

/// The fraction of the light reaching pixel (`x`, `y`) of `image`, read through `levels` (None
/// where the light barely shows).
fn measured_fraction(image: &Image, levels: &[Image], x: u32, y: u32) -> Option<f64> {
    let sum = |i: &Image| {
        let p = common::pixel(i, x, y);
        f64::from(p[0]) + f64::from(p[1]) + f64::from(p[2])
    };
    let v: Vec<f64> = levels.iter().map(sum).collect();
    let (lo, hi) = (v[0], v[v.len() - 1]);
    if hi - lo < 24.0 {
        return None;
    }
    let s = sum(image);
    if s <= lo {
        return Some(0.0);
    }
    let j = v.windows(2).position(|w| s <= w[1]).unwrap_or(v.len() - 2);
    let t = if v[j + 1] > v[j] {
        (s - v[j]) / (v[j + 1] - v[j])
    } else {
        0.0
    };
    Some(((j as f64 + t.clamp(0.0, 1.0)) / 32.0).min(1.0))
}

/// Per column of the floor behind the wall (x 1.2–4 m; rows within 0.25 m of z = 0), the mean
/// measured and analytic fractions of the light.
fn penumbra_profile(image: &Image, levels: &[Image], w: Wall) -> Vec<(f64, f64)> {
    let (y0, y1) = (SIZE.1 / 2 - 10, SIZE.1 / 2 + 10);
    (0..SIZE.0)
        .filter(|x| (1.2..4.0).contains(&floor_at(*x, 0).x))
        .filter_map(|x| {
            let pairs: Vec<(f64, f64)> = (y0..y1)
                .filter_map(|y| {
                    let m = measured_fraction(image, levels, x, y)?;
                    Some((m, analytic_fraction(floor_at(x, y), w)))
                })
                .collect();
            let n = pairs.len() as f64;
            (n > 0.0).then(|| {
                let (m, a) = pairs
                    .iter()
                    .fold((0.0, 0.0), |(m, a), p| (m + p.0, a + p.1));
                (m / n, a / n)
            })
        })
        .collect()
}

/// The mean absolute and the signed mean difference of a profile from its analytic values, over
/// the columns where either is partly lit (the penumbra).
fn profile_error(profile: &[(f64, f64)]) -> (f64, f64) {
    let partial = |f: f64| (0.01..0.99).contains(&f);
    let pen: Vec<_> = profile
        .iter()
        .filter(|(m, a)| partial(*m) || partial(*a))
        .collect();
    let n = pen.len().max(1) as f64;
    let abs = pen.iter().map(|(m, a)| (m - a).abs()).sum::<f64>() / n;
    let signed = pen.iter().map(|(m, a)| m - a).sum::<f64>() / n;
    (abs, signed)
}

/// The analytic penumbra's scene: a 0.4 m light 1.5 m up behind a 0.5 m wall.
fn penumbra_wall() -> Wall {
    Wall {
        height: 0.5,
        radius: 0.4,
        ..Wall::default()
    }
}

/// SMRT's and PCSS's penumbrae behind a straight wall follow the closed-form one (the light's disc
/// cut by the wall's top edge, seen from each floor point): column means over 20 rows, read
/// through a per-pixel calibration of the light's brightness, within the mean absolute error (over
/// the penumbra's columns) and the lightening bias each method meets.
#[test]
fn smrt_penumbra_follows_the_analytic_disc() {
    for mut r in meshlet_renderers() {
        let w = penumbra_wall();
        with_settings(&mut r, VsmSettings::default());
        let levels = calibration(&mut r, w);
        let pcss = penumbra_profile(&shot(&mut r, wall_with(w)), &levels, w);
        with_settings(&mut r, smrt());
        let smrt = penumbra_profile(&shot(&mut r, wall_with(w)), &levels, w);
        let (pe, ps) = profile_error(&pcss);
        let (se, ss) = profile_error(&smrt);
        println!("analytic penumbra: SMRT {se:.4} (bias {ss:+.4}), PCSS {pe:.4} (bias {ps:+.4})");
        for (k, ((m, a), (p, _))) in smrt.iter().zip(&pcss).enumerate().take(48).step_by(2) {
            println!("  col {k}: analytic {a:.3} smrt {m:.3} pcss {p:.3}");
        }
        // Measured on Vulkan (the Linux machine): SMRT 0.101 (+0.061), PCSS 0.094 (+0.088). Flipping the
        // extrapolation's or the slope's sign gives SMRT 0.125 (+0.125); the PCSS search's slope
        // bias with the wrong sign gives PCSS 0.108.
        assert!(
            se <= 0.115 && ss <= 0.09,
            "SMRT's penumbra: error {se}, bias {ss}"
        );
        assert!(pe <= 0.10, "PCSS's penumbra: error {pe}, bias {ps}");
    }
}

/// With nothing between the light and the floor, sized lights light the floor exactly as an
/// unshadowed light does, under SMRT and PCSS, for a light 1.5 m up and one grazing the floor at
/// 0.4 m: no ray or tap mistakes the receiver for its own occluder.
#[test]
fn an_unoccluded_sized_light_is_whole() {
    for mut r in meshlet_renderers() {
        for light_y in [1.5, 0.4] {
            let w = Wall {
                radius: 0.4,
                casts: false,
                light_y,
                ..Wall::default()
            };
            with_settings(&mut r, VsmSettings::default());
            let open = shot(
                &mut r,
                wall_with(Wall {
                    shadowed: false,
                    ..w
                }),
            );
            let pcss = shot(&mut r, wall_with(w));
            with_settings(&mut r, smrt());
            let smrt = shot(&mut r, wall_with(w));
            let (dp, ds) = (
                common::differing(&open, &pcss, 2),
                common::differing(&open, &smrt, 2),
            );
            println!("light {light_y} m up: PCSS {dp} px, SMRT {ds} px darker than unshadowed");
            assert!(
                dp <= 10 && ds <= 10,
                "light {light_y} m: PCSS {dp}, SMRT {ds}"
            );
        }
    }
}

/// A zero-size light under SMRT takes the hard PCF path: its image equals PCSS's bit for bit.
#[test]
fn zero_radius_smrt_is_the_hard_shadow() {
    for mut r in meshlet_renderers() {
        with_settings(&mut r, VsmSettings::default());
        let pcf = shot(&mut r, wall_of(0.5, 0.0, true));
        with_settings(&mut r, smrt());
        let smrt = shot(&mut r, wall_of(0.5, 0.0, true));
        assert_eq!(common::differing(&pcf, &smrt, 0), 0);
    }
}

/// The umbra stays dark for every ray and step count from two steps up (one step can't see the
/// wall from both sides): every sample, the last near the receiver included, is marched.
#[test]
fn smrt_umbra_holds_for_any_ray_and_step_count() {
    for mut r in meshlet_renderers() {
        with_settings(&mut r, VsmSettings::default());
        let hard = shot(&mut r, wall_scene(0.0, true));
        for (rays, steps) in [(1, 2), (8, 2), (2, 8), (16, 32)] {
            with_settings(&mut r, smrt_with(rays, steps));
            let soft = shot(&mut r, wall_scene(0.3, true));
            let lit = umbra()
                .filter(|(x, y)| {
                    let (a, b) = (common::pixel(&hard, *x, *y), common::pixel(&soft, *x, *y));
                    a.iter().zip(b).any(|(p, q)| p.abs_diff(q) > 1)
                })
                .count();
            assert_eq!(lit, 0, "{rays} rays × {steps} steps lit {lit} umbra pixels");
        }
    }
}

/// Penumbra pixels (between a tenth and nine tenths of the light) in rows near z = 0.
fn partial_pixels(image: &Image, levels: &[Image]) -> usize {
    (SIZE.1 / 2 - 10..SIZE.1 / 2 + 10)
        .flat_map(|y| (0..SIZE.0).map(move |x| (x, y)))
        .filter(|(x, _)| floor_at(*x, 0).x > 1.2)
        .filter(|(x, y)| {
            measured_fraction(image, levels, *x, *y).is_some_and(|f| (0.1..0.9).contains(&f))
        })
        .count()
}

/// `smrt_rays` counts rays and `smrt_steps` steps: one ray of 16 steps is all or nothing per pixel
/// (no partial light), while 16 rays of one step each grade the penumbra.
#[test]
fn smrt_rays_and_steps_mean_what_they_say() {
    for mut r in meshlet_renderers() {
        let w = penumbra_wall();
        with_settings(&mut r, VsmSettings::default());
        let levels = calibration(&mut r, w);
        with_settings(&mut r, smrt_with(1, 16));
        let one_ray = partial_pixels(&shot(&mut r, wall_with(w)), &levels);
        with_settings(&mut r, smrt_with(16, 1));
        let sixteen = partial_pixels(&shot(&mut r, wall_with(w)), &levels);
        println!("partial pixels: 1 ray × 16 steps {one_ray}, 16 rays × 1 step {sixteen}");
        assert!(one_ray <= 4, "one ray grades {one_ray} pixels");
        assert!(sixteen > 40, "sixteen rays grade only {sixteen} pixels");
    }
}
