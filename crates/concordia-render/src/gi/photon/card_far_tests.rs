//! The surface cache's cards and the far field (M10 10.7, S10): card shadow rays and radiosity
//! continue past the clipmap through 9.8b2's `far_trace`, so geometry beyond it blocks the sun
//! and the sky for the cards too. The clipmap here is the tests' two levels (±16 m round the eye).

use concordia_core::id::EntityId;
use concordia_core::math::{Quat, Vec3};
use concordia_photon::clipmap::ClipmapSettings;
use concordia_render_types::{candela, distance_window};

use super::card_light::CardLightSettings;
use super::sdf_atlas::SdfAtlas;
use super::surface_cache::{CacheTarget, CachedCard};
use super::test_support::{Boxes, renderer_on, renderer_with_sky};
use crate::{DirectionalLight, PointLight, Renderer};

const ALBEDO: f32 = 0.6;
const SUN_LUX: f32 = 3.0;
const EYE: Vec3 = Vec3::new(0.0, 3.0, 5.0);
const CUBE: &str = "builtin:mesh/cube";
/// Radius 0.5.
const SPHERE: &str = "builtin:mesh/sphere";
/// The tests' clipmap: two levels, ±16 m round the eye (its coarsest voxel 0.25 m).
fn two_levels() -> ClipmapSettings {
    ClipmapSettings {
        levels: 2,
        ..ClipmapSettings::default()
    }
}
/// The 6 × 6 m ground the cards are read on.
const GROUND: (Vec3, Vec3) = (Vec3::new(0.0, -0.1, 0.0), Vec3::new(6.0, 0.2, 6.0));
/// A wall 40 m out along −Z, past the clipmap, tall enough to hide the low sun from the ground.
const WALL_AT: Vec3 = Vec3::new(0.0, 15.0, -42.0);
const WALL_SIZE: Vec3 = Vec3::new(60.0, 40.0, 4.0);
/// The same wall 40 m out behind the eye, out of the sun's way.
const BEHIND_AT: Vec3 = Vec3::new(0.0, 15.0, 46.0);
/// A roof 40 m over the ground, past the clipmap, hiding most of the sky.
const ROOF_AT: Vec3 = Vec3::new(0.0, 45.0, 0.0);
const ROOF_SIZE: Vec3 = Vec3::new(200.0, 10.0, 200.0);
/// The sky's radiance (uniform).
const SKY: f32 = 0.5;
/// A point light 90 m out, beyond the clipmap, on the line from the ground to the low sun.
const LAMP_AT: Vec3 = Vec3::new(0.0, 40.0, -80.0);
const LAMP_LUMENS: f32 = 2.0e6;
const LAMP_RANGE: f32 = 300.0;

/// Towards the sun: low over −Z.
fn to_sun() -> Vec3 {
    Vec3::new(0.0, 0.5, -1.0).normalize()
}

/// A uniform sky of [`SKY`] as SH9 irradiance (DC only).
fn sky() -> [Vec3; 9] {
    let mut sh = [Vec3::ZERO; 9];
    sh[0] = Vec3::splat(SKY * std::f32::consts::PI / 0.282_095);
    sh
}

/// A grey shape: a built-in mesh, its centre and its size.
type Shape = (&'static str, Vec3, Vec3);

/// A cube shape.
fn cube((at, size): (Vec3, Vec3)) -> Shape {
    (CUBE, at, size)
}

/// A scene lit directly (no radiosity): the clipmap, the sun's direction (towards it), a shadowed
/// point light, the shape whose top card is read, and the other shapes.
struct Direct<'a> {
    clip: ClipmapSettings,
    sun: Option<Vec3>,
    lamp: Option<Vec3>,
    ground: Shape,
    shapes: &'a [Shape],
}

impl Default for Direct<'_> {
    fn default() -> Self {
        Self {
            clip: two_levels(),
            sun: Some(to_sun()),
            lamp: None,
            ground: cube(GROUND),
            shapes: &[],
        }
    }
}

impl Direct<'_> {
    /// The scene after three frames from [`EYE`]: the renderer, the ground's and the shapes'
    /// entities; `None` without a device.
    fn render(&self) -> Option<(Renderer, EntityId, Vec<EntityId>)> {
        let settings = CardLightSettings {
            rays: 0,
            budget: u64::MAX,
            ..CardLightSettings::default()
        };
        let device = crate::test_gpu::device()?;
        // A volume made first takes 3D bindless slot 0, as the renderer's other volumes may, so
        // the far field must find its distance-field atlas by its own index.
        SdfAtlas::new(device.as_ref(), 1).unwrap();
        let mut r = renderer_on(device, settings, None, self.clip)?;
        let mut boxes = Boxes::new();
        let grey = boxes.material("grey", ALBEDO, 0.0);
        let (mesh, at, size) = self.ground;
        let ground = boxes.shape(mesh, &grey, at, size);
        let shapes = self
            .shapes
            .iter()
            .map(|&(mesh, at, size)| boxes.shape(mesh, &grey, at, size))
            .collect();
        if let Some(dir) = self.sun {
            let sun = boxes.spawn_at(Vec3::ZERO, Quat::from_rotation_arc(Vec3::NEG_Z, -dir));
            let d = DirectionalLight {
                illuminance_lux: SUN_LUX,
                shadows: None,
                ..Default::default()
            };
            boxes.world.insert(sun, d).unwrap();
        }
        if let Some(at) = self.lamp {
            let lamp = boxes.spawn_at(at, Quat::IDENTITY);
            let point = PointLight {
                intensity_lumens: LAMP_LUMENS,
                range: LAMP_RANGE,
                shadows: Some(Default::default()),
                ..PointLight::default()
            };
            boxes.world.insert(lamp, point).unwrap();
        }
        for _ in 0..3 {
            boxes.frame(&mut r, EYE, Vec3::ZERO);
        }
        Some((r, ground, shapes))
    }

    /// The ground's top card's inner radiance, the renderer and the shapes' entities.
    fn ground_radiance(&self) -> Option<(Vec<f32>, Renderer, Vec<EntityId>)> {
        let (mut r, ground, shapes) = self.render()?;
        let top = card(&mut r, ground, 1, true);
        Some((inner(&mut r, &top, CacheTarget::Radiance), r, shapes))
    }
}

/// `entity`'s captured card facing `axis`, `positive`.
fn card(r: &mut Renderer, entity: EntityId, axis: usize, positive: bool) -> CachedCard {
    let cache = r.surface_cache().expect("the technique's cache");
    let card = cache
        .cards()
        .into_iter()
        .find(|c| {
            c.entity == entity && c.card.facing.axis == axis && c.card.facing.positive == positive
        })
        .expect("the card");
    assert!(card.captured, "captured: {card:?}");
    card
}

/// `target`'s covered texels of `card` at least a fifth of its side from every edge (channel 1).
fn inner(r: &mut Renderer, card: &CachedCard, target: CacheTarget) -> Vec<f32> {
    let device = r.device().clone();
    let cache = r.surface_cache().expect("the technique's cache");
    let values = cache.read(device.as_ref(), target, card.rect).unwrap();
    let depth = cache
        .read(device.as_ref(), CacheTarget::Normal, card.rect)
        .unwrap();
    let (w, h) = (card.rect.width, card.rect.height);
    let (mx, my) = (w / 5, h / 5);
    (my..h - my)
        .flat_map(|y| (mx..w - mx).map(move |x| (y * w + x) as usize))
        .filter(|&i| depth[i][3] >= 0.5)
        .map(|i| values[i][1])
        .collect()
}

fn mean(values: &[f32]) -> f32 {
    assert!(values.len() > 20, "{} texels", values.len());
    values.iter().sum::<f32>() / values.len() as f32
}

/// The radiance of a grey surface facing `n` lit by the sun from `to_sun`.
fn sunlit_by(n: Vec3, to_sun: Vec3) -> f32 {
    ALBEDO / std::f32::consts::PI * SUN_LUX * n.dot(to_sun).max(0.0)
}

/// The radiance of a grey surface facing `n` lit by the low sun.
fn sunlit_radiance(n: Vec3) -> f32 {
    sunlit_by(n, to_sun())
}

/// The ground's top card's radiance (direct light only, the low sun) with grey boxes at
/// `blocks`; the renderer and the boxes' entities, for further reads.
fn ground_radiance(blocks: &[(Vec3, Vec3)]) -> Option<(Vec<f32>, Renderer, Vec<EntityId>)> {
    let shapes: Vec<Shape> = blocks.iter().map(|&b| cube(b)).collect();
    Direct {
        shapes: &shapes,
        ..Direct::default()
    }
    .ground_radiance()
}

/// Asserts every value is within `tolerance` (relative) of `want`.
fn assert_all_near(values: &[f32], want: f32, tolerance: f32, what: &str) {
    let worst = values
        .iter()
        .copied()
        .fold(0.0f32, |w, v| w.max((v - want).abs()));
    eprintln!(
        "{what}: mean {}, want {want}, worst error {worst}",
        mean(values)
    );
    assert!(
        worst <= tolerance * want,
        "{what}: a texel is {worst} off {want} (mean {})",
        mean(values)
    );
}

/// Asserts every value is dark: at most 5% of `lit`.
fn assert_all_dark(values: &[f32], lit: f32, what: &str) {
    let most = values.iter().copied().fold(0.0f32, f32::max);
    eprintln!("{what}: mean {}, brightest {most}, lit {lit}", mean(values));
    assert!(
        most <= 0.05 * lit,
        "{what}: a texel reads {most} (lit {lit})"
    );
}

/// A wall beyond the clipmap hides the low sun from the ground: its card goes dark, as the
/// gathers already see it (before 10.7 the card's shadow ray left the clipmap unhit and the
/// ground stayed sunlit). The wall's own sunlit face stays lit (rays from beyond the clipmap start
/// clear of their own surface).
#[test]
fn far_geometry_shadows_the_surface_cache() {
    let Some((ground, mut r, blocks)) = ground_radiance(&[(WALL_AT, WALL_SIZE)]) else {
        return;
    };
    let lit = sunlit_radiance(Vec3::Y);
    let got = mean(&ground);
    eprintln!("ground under the far wall: {got} (sunlit {lit})");
    assert!(
        ground.iter().all(|&v| v <= 0.05 * lit),
        "the far wall shadows the ground's card: mean {got}, sunlit {lit}"
    );
    let face = card(&mut r, blocks[0], 2, false);
    let want = sunlit_radiance(Vec3::NEG_Z);
    let wall = mean(&inner(&mut r, &face, CacheTarget::Radiance));
    eprintln!("the wall's sunlit face: {wall} (want {want})");
    assert!(
        (wall - want).abs() <= 0.05 * want,
        "the wall's sunlit face reads {wall}, not {want}"
    );
}

/// With nothing beyond the clipmap the ground's card is sunlit as the CPU has it, and far
/// geometry out of the sun's way leaves it bitwise unchanged.
#[test]
fn cards_with_nothing_beyond_the_clipmap_are_unchanged() {
    let Some((open, ..)) = ground_radiance(&[]) else {
        return;
    };
    let lit = sunlit_radiance(Vec3::Y);
    for &v in &open {
        assert!(
            (v - lit).abs() <= 0.01 * lit,
            "open ground {v}, sunlit {lit}"
        );
    }
    let Some((behind, ..)) = ground_radiance(&[(BEHIND_AT, WALL_SIZE)]) else {
        return;
    };
    assert_eq!(open.len(), behind.len());
    let differ = open
        .iter()
        .zip(&behind)
        .filter(|(a, b)| a.to_bits() != b.to_bits())
        .count();
    assert_eq!(
        differ, 0,
        "{differ} texels changed with a wall behind the eye"
    );
}

/// The cosine-weighted share of the hemisphere over a point that a centred, level rectangle
/// `size` (x, z) at `height` above it covers (four corner-aligned quarters; the view factor of
/// parallel rectangles).
fn roof_share(size: (f32, f32), height: f32) -> f32 {
    let (a, b) = (size.0 / 2.0 / height, size.1 / 2.0 / height);
    let (ra, rb) = ((1.0 + a * a).sqrt(), (1.0 + b * b).sqrt());
    let quarter =
        (a / ra * (b / ra).atan() + b / rb * (a / rb).atan()) / (2.0 * std::f32::consts::PI);
    4.0 * quarter
}

/// A roof beyond the clipmap hides most of the sky from the ground's card radiosity: what it
/// gathers is the open sky's share plus the roof's underside (lit by the sky below it), not the
/// open sky (before 10.7 every radiosity ray left the clipmap unhit and read the sky).
#[test]
fn far_geometry_occludes_the_sky_for_card_radiosity() {
    the_far_roof_hides_the_sky(false);
}

/// The same with the cards' far rays as ray queries (on devices with them; M7 7.0d).
#[test]
fn ray_queries_occlude_the_sky_for_card_radiosity() {
    the_far_roof_hides_the_sky(true);
}

/// The ground's gathered irradiance under a far roof, against the roof's share of the sky.
fn the_far_roof_hides_the_sky(ray_queries: bool) {
    let settings = CardLightSettings {
        rays: 4,
        floor: 0.1,
        budget: u64::MAX,
        ray_queries,
        means: false,
    };
    let Some(mut r) = renderer_with_sky(settings, Some(sky())) else {
        return;
    };
    let mut boxes = Boxes::new();
    let grey = boxes.material("grey", ALBEDO, 0.0);
    let ground = boxes.block(&grey, Vec3::new(0.0, -0.1, 0.0), Vec3::new(6.0, 0.2, 6.0));
    let roof = boxes.block(&grey, ROOF_AT, ROOF_SIZE);
    for _ in 0..60 {
        boxes.frame(&mut r, EYE, Vec3::ZERO);
    }
    let top = card(&mut r, ground, 1, true);
    let got = mean(&inner(&mut r, &top, CacheTarget::Indirect));
    let open = std::f32::consts::PI * SKY;
    let share = roof_share((ROOF_SIZE.x, ROOF_SIZE.z), ROOF_AT.y - ROOF_SIZE.y / 2.0);
    // The underside sees the open sky below it: radiance albedo × the sky's.
    let want = open * (1.0 - share) + share * std::f32::consts::PI * ALBEDO * SKY;
    let under = card(&mut r, roof, 1, false);
    let underside = mean(&inner(&mut r, &under, CacheTarget::Radiance));
    eprintln!(
        "ground's gathered irradiance {got}; want {want} (open sky {open}, roof share {share}); \
         the roof's underside {underside}"
    );
    assert!(
        (got - want).abs() <= 0.1 * want,
        "the ground gathers {got}, not {want} (the open sky gives {open})"
    );
}

/// A point light beyond the clipmap, behind the far wall: the wall shadows it for the ground's
/// card as it does the sun (the cards' punctual shadow rays reach the far field too). Without the
/// wall the ground reads the CPU's irradiance.
#[test]
fn far_geometry_shadows_punctual_lights_for_the_surface_cache() {
    let lamp = Direct {
        sun: None,
        lamp: Some(LAMP_AT),
        ..Direct::default()
    };
    let Some((open, ..)) = lamp.ground_radiance() else {
        return;
    };
    // The middle of the ground (the inner texels span ±1.8 m; the light is 90 m away).
    let to_lamp = LAMP_AT - Vec3::ZERO;
    let l = to_lamp.normalize();
    let e = candela(LAMP_LUMENS) * distance_window(to_lamp.length_squared(), LAMP_RANGE) * l.y;
    let lit = ALBEDO / std::f32::consts::PI * e;
    assert_all_near(&open, lit, 0.1, "the ground under the far lamp");
    let walled = [cube((WALL_AT, WALL_SIZE))];
    let Some((shadowed, ..)) = Direct {
        shapes: &walled,
        ..lamp
    }
    .ground_radiance() else {
        return;
    };
    assert_all_dark(
        &shadowed,
        lit,
        "the ground behind the far wall from the lamp",
    );
}

/// The far field is traced through its own distance fields (the atlas): sun rays passing a far
/// sphere 0.5 to 4 m from its side, through the band of its field that holds bricks, pass, while
/// rays aimed at it are blocked.
#[test]
fn light_passes_beside_far_geometry() {
    let radius = 10.0;
    let on_ray = Vec3::ZERO + to_sun() * 60.0;
    // The inner texels span ±1.8 m in x: their rays pass 0.5 to 4.1 m from the sphere's side.
    let beside_at = on_ray + Vec3::X * (radius + 0.5 + 1.8);
    let size = Vec3::splat(2.0 * radius);
    let lit = sunlit_radiance(Vec3::Y);
    for (at, blocked) in [(beside_at, false), (on_ray, true)] {
        let shapes = [(SPHERE, at, size)];
        let Some((ground, ..)) = Direct {
            shapes: &shapes,
            ..Direct::default()
        }
        .ground_radiance() else {
            return;
        };
        if blocked {
            assert_all_dark(&ground, lit, "the ground behind the far sphere");
        } else {
            assert_all_near(&ground, lit, 0.01, "the ground beside the far sphere");
        }
    }
}

/// A card beyond the clipmap is shadowed by far geometry between it and the clipmap: its shadow
/// ray, heading for the clipmap, is traced through the far field from where it starts, not from
/// where it would leave the clipmap.
#[test]
fn far_geometry_between_a_far_card_and_the_clipmap_shadows_it() {
    // Towards the sun: low over +Z, so the slab's shadow rays head into the clipmap.
    let to_sun = Vec3::new(0.0, 0.5, 1.0).normalize();
    let slab = (Vec3::new(0.0, -0.1, -40.0), Vec3::new(10.0, 0.2, 10.0));
    let lit = sunlit_by(Vec3::Y, to_sun);
    let blocker = [cube((
        Vec3::new(0.0, 4.0, -32.0),
        Vec3::new(14.0, 6.0, 6.0),
    ))];
    for (shapes, blocked) in [(&[][..], false), (&blocker[..], true)] {
        let Some((far, ..)) = Direct {
            sun: Some(to_sun),
            ground: cube(slab),
            shapes,
            ..Direct::default()
        }
        .ground_radiance() else {
            return;
        };
        if blocked {
            assert_all_dark(&far, lit, "the far slab behind the far box");
        } else {
            assert_all_near(&far, lit, 0.05, "the open far slab");
        }
    }
}

/// On the default clipmap (four levels; 1 m voxels on the coarsest, ±64 m) a thick ground reaching
/// past the clipmap, in the far table (its field's bounds metres over its top, so its cards' rays
/// start inside them), stays sunlit on every level and beyond: card rays start two
/// voxels of the level holding them clear of their surface (before 10.7 two of the finest's, so
/// the coarser levels, which stop half their voxel from a surface, shadowed the ground's card
/// beyond ±16 m), and rays starting within the clipmap trace the far field only from where they
/// leave it (from their start the far trace, which stops half a coarsest voxel from a surface,
/// would hit their own ground).
#[test]
fn cards_on_geometry_reaching_past_the_clipmap_stay_lit() {
    let to_sun = Vec3::new(0.2, 1.0, -0.3).normalize();
    let ground = (Vec3::new(0.0, -10.0, 0.0), Vec3::new(300.0, 20.0, 300.0));
    let Some((texels, ..)) = Direct {
        clip: ClipmapSettings::default(),
        sun: Some(to_sun),
        ground: cube(ground),
        ..Direct::default()
    }
    .ground_radiance() else {
        return;
    };
    assert_all_near(&texels, sunlit_by(Vec3::Y, to_sun), 0.02, "the wide ground");
}
