//! The surface cache's cards and the far field (M10 10.7, S10): card shadow rays and radiosity
//! continue past the clipmap through 9.8b2's `far_trace`, so geometry beyond it blocks the sun
//! and the sky for the cards too. The clipmap here is the tests' two levels (±16 m round the eye).

use concordia_core::id::EntityId;
use concordia_core::math::{Quat, Vec3};

use super::card_light::CardLightSettings;
use super::surface_cache::{CacheTarget, CachedCard};
use super::test_support::{Boxes, renderer, renderer_with_sky};
use crate::{DirectionalLight, Renderer};

const ALBEDO: f32 = 0.6;
const SUN_LUX: f32 = 3.0;
const EYE: Vec3 = Vec3::new(0.0, 3.0, 5.0);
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

/// Direct light alone: no radiosity.
fn direct_only() -> Option<Renderer> {
    renderer(CardLightSettings {
        rays: 0,
        budget: u64::MAX,
        ..CardLightSettings::default()
    })
}

/// The grey ground under the sun, with a grey box at each of `blocks`; the ground's and the
/// blocks' entities.
fn sunlit(boxes: &mut Boxes, blocks: &[(Vec3, Vec3)]) -> (EntityId, Vec<EntityId>) {
    let grey = boxes.material("grey", ALBEDO, 0.0);
    let ground = boxes.block(&grey, Vec3::new(0.0, -0.1, 0.0), Vec3::new(6.0, 0.2, 6.0));
    let blocks = blocks
        .iter()
        .map(|&(at, size)| boxes.block(&grey, at, size))
        .collect();
    let sun = boxes.spawn_at(Vec3::ZERO, Quat::from_rotation_arc(Vec3::NEG_Z, -to_sun()));
    let d = DirectionalLight {
        illuminance_lux: SUN_LUX,
        shadows: None,
        ..Default::default()
    };
    boxes.world.insert(sun, d).unwrap();
    (ground, blocks)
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

/// The sunlit radiance of a grey surface facing `n`.
fn sunlit_radiance(n: Vec3) -> f32 {
    ALBEDO / std::f32::consts::PI * SUN_LUX * n.dot(to_sun()).max(0.0)
}

/// The ground's top card's radiance (direct light only) with grey boxes at `blocks`, after three
/// frames; and the renderer, for further reads.
fn ground_radiance(blocks: &[(Vec3, Vec3)]) -> Option<(Vec<f32>, Renderer, Vec<EntityId>)> {
    let mut r = direct_only()?;
    let mut boxes = Boxes::new();
    let (ground, blocks) = sunlit(&mut boxes, blocks);
    for _ in 0..3 {
        boxes.frame(&mut r, EYE, Vec3::ZERO);
    }
    let top = card(&mut r, ground, 1, true);
    Some((inner(&mut r, &top, CacheTarget::Radiance), r, blocks))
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
    let settings = CardLightSettings {
        rays: 4,
        floor: 0.1,
        budget: u64::MAX,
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
