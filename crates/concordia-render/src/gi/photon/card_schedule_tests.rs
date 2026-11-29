//! The surface cache's update scheduler (M9 9.4c): under a lighting budget, cards a change
//! touched are relit first (largest on screen first) and the rest round robin; an instance that
//! moves has its cards recaptured.

use concordia_core::id::EntityId;
use concordia_core::math::{Mat4, Quat, Vec3};
use concordia_render_types::{candela, distance_window};
use concordia_scene::builtin::Transform;

use super::card_light::CardLightSettings;
use super::surface_cache::{CacheTarget, CachedCard};
use super::test_support::{Boxes, renderer, texel_point};
use crate::{PointLight, Renderer};

/// About one large card's texels a frame.
const BUDGET: u64 = 128 * 128;
const ALBEDO: f32 = 0.6;
const LUMENS: f32 = 3000.0;
const RANGE: f32 = 15.0;
const EYE: Vec3 = Vec3::new(0.0, 3.0, 5.0);
const BOX_AT: Vec3 = Vec3::new(2.0, 0.4, -2.0);

/// A ground slab, a box near one corner and a point light; their entities.
fn scene(boxes: &mut Boxes, light_at: Vec3) -> (EntityId, EntityId, EntityId) {
    let grey = boxes.material("grey", ALBEDO, 0.0);
    let ground = boxes.block(&grey, Vec3::new(0.0, -0.1, 0.0), Vec3::new(6.0, 0.2, 6.0));
    let block = boxes.block(&grey, BOX_AT, Vec3::splat(0.8));
    let light = boxes.spawn_at(light_at, Quat::IDENTITY);
    let point = PointLight {
        intensity_lumens: LUMENS,
        range: RANGE,
        ..PointLight::default()
    };
    boxes.world.insert(light, point).unwrap();
    (ground, block, light)
}

/// Direct light alone, within the budget.
fn budgeted() -> Option<Renderer> {
    renderer(CardLightSettings {
        rays: 0,
        budget: BUDGET,
        ..CardLightSettings::default()
    })
}

fn cards(r: &mut Renderer) -> Vec<CachedCard> {
    r.surface_cache().expect("the technique's cache").cards()
}

fn move_to(boxes: &mut Boxes, entity: EntityId, at: Vec3, scale: Vec3) {
    let t = Transform {
        translation: at,
        rotation: Quat::IDENTITY,
        scale,
    };
    boxes.world.insert(entity, t).unwrap();
}

/// The ground's top card's radiance against the light at `light_at` on the CPU, over the texels
/// at least a metre from the box (none of its shadow or bounce reaches them).
fn assert_ground_lit_from(r: &mut Renderer, ground: EntityId, light_at: Vec3, what: &str) {
    let top = cards(r)
        .into_iter()
        .find(|c| c.entity == ground && c.card.facing.axis == 1 && c.card.facing.positive)
        .expect("the ground's top card");
    let device = r.device().clone();
    let cache = r.surface_cache().expect("the technique's cache");
    let depth = cache
        .read(device.as_ref(), CacheTarget::Normal, top.rect)
        .unwrap();
    let radiance = cache
        .read(device.as_ref(), CacheTarget::Radiance, top.rect)
        .unwrap();
    let (w, h) = (top.rect.width, top.rect.height);
    let mut checked = 0;
    for y in (0..h).step_by(7) {
        for x in (0..w).step_by(7) {
            let i = (y * w + x) as usize;
            let p = texel_point(&top.inv_view_proj, x, y, (w, h), depth[i][2]);
            if (p - BOX_AT).length() < 1.5 {
                continue;
            }
            let to = light_at - p;
            let e =
                candela(LUMENS) * distance_window(to.length_squared(), RANGE) * to.normalize().y;
            let want = ALBEDO / std::f32::consts::PI * e;
            let got = radiance[i][1];
            assert!(
                (got - want).abs() <= 0.05 * want + 2e-3,
                "{what}: texel {x},{y} at {p}: card {got}, CPU {want}"
            );
            checked += 1;
        }
    }
    assert!(checked > 100, "{what}: {checked} texels");
}

#[test]
fn moving_light_updates_card_lighting_within_n_frames() {
    let Some(mut r) = budgeted() else {
        return;
    };
    let mut boxes = Boxes::new();
    let (before, after) = (Vec3::new(1.0, 2.0, 0.5), Vec3::new(-1.5, 2.4, 1.0));
    let (ground, _, light) = scene(&mut boxes, before);
    for _ in 0..30 {
        boxes.frame(&mut r, EYE, Vec3::ZERO);
    }
    assert_ground_lit_from(&mut r, ground, before, "settled");
    // Move the light just after the ground's top card was lit: round robin alone would relight
    // it last.
    let top_lit_now = |r: &mut Renderer| {
        let cache = r.surface_cache().unwrap();
        let frame = cache.frame();
        cache.cards().iter().any(|c| {
            c.entity == ground
                && c.card.facing.axis == 1
                && c.card.facing.positive
                && c.last_lit == frame
        })
    };
    for _ in 0..40 {
        if top_lit_now(&mut r) {
            break;
        }
        boxes.frame(&mut r, EYE, Vec3::ZERO);
    }
    assert!(top_lit_now(&mut r), "the ground's top card is lit in turn");
    let moved_at = r.surface_cache().unwrap().frame();
    let t = Transform {
        translation: after,
        ..Transform::default()
    };
    boxes.world.insert(light, t).unwrap();
    // The ground's top card is the largest on screen: the first relit.
    for _ in 0..2 {
        boxes.frame(&mut r, EYE, Vec3::ZERO);
    }
    assert_ground_lit_from(&mut r, ground, after, "two frames after the move");
    // Every card is relit within one round of the budget.
    let texels: u64 = cards(&mut r)
        .iter()
        .map(|c| u64::from(c.rect.width) * u64::from(c.rect.height))
        .sum();
    for _ in 0..texels.div_ceil(BUDGET) {
        boxes.frame(&mut r, EYE, Vec3::ZERO);
    }
    for c in cards(&mut r) {
        assert!(
            c.last_lit > moved_at,
            "{c:?} not relit since frame {moved_at}"
        );
    }
}

#[test]
fn moving_an_instance_recaptures_its_cards() {
    let Some(mut r) = budgeted() else {
        return;
    };
    let mut boxes = Boxes::new();
    let (_, block, _) = scene(&mut boxes, Vec3::new(1.0, 2.0, 0.5));
    for _ in 0..3 {
        boxes.frame(&mut r, EYE, Vec3::ZERO);
    }
    let to = Vec3::new(-2.0, 0.4, 1.5);
    move_to(&mut boxes, block, to, Vec3::splat(0.8));
    boxes.frame(&mut r, EYE, Vec3::ZERO);
    let world = Mat4::from_scale_rotation_translation(Vec3::splat(0.8), Quat::IDENTITY, to);
    let mine: Vec<CachedCard> = cards(&mut r)
        .into_iter()
        .filter(|c| c.entity == block)
        .collect();
    assert_eq!(mine.len(), 6);
    for c in mine {
        assert!(
            c.captured,
            "recaptured at once (the capture budget is unlimited): {c:?}"
        );
        assert!(
            c.world.abs_diff_eq(world, 1e-5),
            "captured where it is now: {c:?}"
        );
        assert!(c.lit_frames <= 1, "its lighting starts over: {c:?}");
    }
}
