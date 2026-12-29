//! Photon as the GI technique (M9 9.6a): the gathered irradiance the forward pass reads, in rooms
//! of known answers: a furnace, a dark room with a glowing box, and a lit room beside a dark one.

use concordia_core::math::{Quat, Vec3};
use concordia_render_types::{candela, distance_window};

use super::surface_cache::CacheTarget;
use super::technique::{PhotonSettings, PhotonTechnique};
use super::test_support::Boxes;
use crate::{PointLight, Renderer};

pub(super) const RHO: f32 = 0.5;
const WALL: f32 = 0.2;

/// A renderer running Photon with settings that converge in a few dozen frames.
fn photon() -> Option<Renderer> {
    photon_with(PhotonSettings::fast())
}

/// A renderer running Photon with `settings`.
fn photon_with(settings: PhotonSettings) -> Option<Renderer> {
    let device = crate::test_gpu::device()?;
    let mut r = Renderer::new(device, Box::new(crate::test_gpu::compiler())).unwrap();
    r.plug_gi_technique(Box::new(PhotonTechnique::new(settings)));
    Some(r)
}

/// A closed room inside `lo`..`hi` of slabs wearing `material` (overlapping at the edges).
pub(super) fn room(boxes: &mut Boxes, material: &concordia_assets::AssetRef, lo: Vec3, hi: Vec3) {
    let (c, size) = ((lo + hi) / 2.0, hi - lo + Vec3::splat(2.0 * WALL));
    for axis in 0..3 {
        for positive in [false, true] {
            let mut at = c;
            at[axis] = if positive {
                hi[axis] + WALL / 2.0
            } else {
                lo[axis] - WALL / 2.0
            };
            let mut s = size;
            s[axis] = WALL;
            boxes.block(material, at, s);
        }
    }
}

/// The gathered irradiance at the middle `fraction` of the view (rows and columns), averaged.
pub(super) fn gathered_centre(r: &mut Renderer, fraction: f32) -> f32 {
    let (texels, (w, h)) = r.read_screen_gi().expect("Photon gathered this frame");
    let (mx, my) = (
        (w as f32 * (1.0 - fraction) / 2.0) as u32,
        (h as f32 * (1.0 - fraction) / 2.0) as u32,
    );
    let (mut sum, mut n) = (0.0, 0);
    for y in my..h - my {
        for x in mx..w - mx {
            sum += texels[(y * w + x) as usize][1];
            n += 1;
        }
    }
    sum / n as f32
}

#[test]
fn gi_furnace_test_no_energy_gain() {
    let Some(mut r) = photon() else {
        return;
    };
    gather_furnace(&mut r);
}

/// The furnace on the software path whatever the device (M9 9.10, gate item 4): the medium tier's
/// distance-field tracer, no traced reflections, with the radiance cache.
#[test]
fn gi_furnace_test_no_energy_gain_on_the_software_path() {
    let settings = PhotonSettings {
        reflect: None,
        tracing: super::technique::Tracing::Software,
        ..PhotonSettings::fast()
    };
    let Some(mut r) = photon_with(settings) else {
        return;
    };
    gather_furnace(&mut r);
}

/// A closed room emitting 1 nit at albedo ρ, seen from inside: the floor's gather never above
/// π Le / (1 − ρ) by 5%, and within 10% of it after 80 frames.
fn gather_furnace(r: &mut Renderer) {
    let mut boxes = Boxes::new();
    let walls = boxes.material("wall", RHO, 1.0);
    room(
        &mut boxes,
        &walls,
        Vec3::new(-2.0, 0.0, -2.0),
        Vec3::new(2.0, 3.0, 2.0),
    );
    // Looking down at the floor: every wall's radiance settles at Le / (1 − ρ) = 2, so the floor
    // gathers π · 2.
    let expected = std::f32::consts::PI * 1.0 / (1.0 - RHO);
    let mut last = 0.0;
    for frame in 0..80 {
        boxes.frame(r, Vec3::new(0.0, 2.5, 0.3), Vec3::new(0.0, 0.0, 0.0));
        if frame % 10 == 9 {
            last = gathered_centre(r, 0.4);
            assert!(
                last <= expected * 1.05,
                "frame {frame}: {last} over π Le / (1 − ρ) = {expected}"
            );
        }
    }
    assert!(
        (last - expected).abs() <= 0.1 * expected,
        "settled at {last}, not {expected}"
    );
}

/// The furnace for reflections (M9 9.7d): their hits take the larger of the card's radiosity and
/// the radiance cache's irradiance, which must not add light. In the same furnace every wall's
/// radiance is Le / (1 − ρ) = 2, so the floor's first lobe reflects 2, never more.
#[test]
fn reflection_furnace_test_no_energy_gain() {
    let Some(mut r) = photon() else {
        return;
    };
    let mut boxes = Boxes::new();
    let walls = boxes.material("wall", RHO, 1.0);
    room(
        &mut boxes,
        &walls,
        Vec3::new(-2.0, 0.0, -2.0),
        Vec3::new(2.0, 3.0, 2.0),
    );
    let expected = 1.0 / (1.0 - RHO);
    let mut last = 0.0;
    for frame in 0..80 {
        boxes.frame(&mut r, Vec3::new(0.0, 2.5, 0.3), Vec3::new(0.0, 0.0, 0.0));
        if frame % 10 == 9 {
            let (texels, (w, h)) = r
                .read_screen_reflection(super::gather::ReflectionLobe::First)
                .expect("Photon traced reflections");
            let (mx, my) = (w * 3 / 10, h * 3 / 10);
            let (mut sum, mut n) = (0.0, 0);
            for y in my..h - my {
                for x in mx..w - mx {
                    sum += texels[(y * w + x) as usize][1];
                    n += 1;
                }
            }
            last = sum / n as f32;
            assert!(
                last <= expected * 1.05,
                "frame {frame}: reflected {last} over Le / (1 − ρ) = {expected}"
            );
        }
    }
    assert!(
        (last - expected).abs() <= 0.1 * expected,
        "reflections settled at {last}, not {expected}"
    );
}

#[test]
fn emissive_surfaces_light_a_dark_room() {
    let Some(mut r) = photon() else {
        return;
    };
    let mut boxes = Boxes::new();
    let walls = boxes.material("wall", RHO, 0.0);
    let glow = boxes.material("glow", 0.0, 20.0);
    room(
        &mut boxes,
        &walls,
        Vec3::new(-2.0, 0.0, -2.0),
        Vec3::new(2.0, 3.0, 2.0),
    );
    boxes.block(&glow, Vec3::new(0.0, 0.25, 0.0), Vec3::new(0.6, 0.5, 0.6));
    for _ in 0..40 {
        boxes.frame(&mut r, Vec3::new(0.0, 2.6, 1.2), Vec3::new(0.0, 0.0, 0.0));
    }
    // The floor round the box is lit by it; the view's centre is the box itself (no irradiance
    // asked of an emitter's top), so compare a ring near it with the frame's edge, farther off.
    let near = gathered_centre(&mut r, 0.6);
    let all = gathered_centre(&mut r, 1.0);
    assert!(all > 0.5, "the dark room is lit by the glowing box: {all}");
    assert!(near > all, "nearer the box is brighter: {near} vs {all}");
}

#[test]
fn no_light_leaks_through_20cm_walls() {
    let Some(mut lit_side) = photon() else {
        return;
    };
    let mut boxes = Boxes::new();
    let walls = boxes.material("wall", RHO, 0.0);
    // Two rooms sharing the wall at x = 0 (20 cm thick): the light is in the one at x < 0.
    room(
        &mut boxes,
        &walls,
        Vec3::new(-4.2, 0.0, -2.0),
        Vec3::new(-0.1, 3.0, 2.0),
    );
    room(
        &mut boxes,
        &walls,
        Vec3::new(0.1, 0.0, -2.0),
        Vec3::new(4.2, 3.0, 2.0),
    );
    let light = boxes.spawn_at(Vec3::new(-0.6, 2.0, 0.0), Quat::IDENTITY);
    let point = PointLight {
        intensity_lumens: 20_000.0,
        range: 20.0,
        shadows: Some(Default::default()),
        ..PointLight::default()
    };
    boxes.world.insert(light, point).unwrap();
    // The lit room's floor, then the dark room's, each seen from inside.
    for _ in 0..40 {
        boxes.frame(
            &mut lit_side,
            Vec3::new(-2.0, 2.6, 0.5),
            Vec3::new(-2.0, 0.0, 0.0),
        );
    }
    let lit = gathered_centre(&mut lit_side, 0.5);
    let Some(mut dark_side) = photon() else {
        return;
    };
    for _ in 0..40 {
        boxes.frame(
            &mut dark_side,
            Vec3::new(2.0, 2.6, 0.5),
            Vec3::new(2.0, 0.0, 0.0),
        );
    }
    let dark = gathered_centre(&mut dark_side, 0.5);
    // The light right by the wall would reach the dark floor at this much through no wall.
    let unblocked = candela(20_000.0) * distance_window(4.0 + 4.0, 20.0) * 0.7;
    assert!(lit > 1.0, "the lit room gathers light: {lit}");
    assert!(
        dark <= 0.01 * lit && dark <= 0.01 * unblocked,
        "the dark room gathers {dark} through the wall (lit room {lit})"
    );
}

/// A closed room with a doorway in its +x wall, a door filling it, and a light outside.
fn door_scene(boxes: &mut Boxes) -> concordia_core::id::EntityId {
    let walls = boxes.material("wall", RHO, 0.0);
    let (lo, hi) = (Vec3::new(-2.0, 0.0, -2.0), Vec3::new(2.0, 3.0, 2.0));
    let (c, size) = ((lo + hi) / 2.0, hi - lo + Vec3::splat(2.0 * WALL));
    for axis in 0..3 {
        for positive in [false, true] {
            let mut at = c;
            at[axis] = if positive {
                hi[axis] + WALL / 2.0
            } else {
                lo[axis] - WALL / 2.0
            };
            let mut s = size;
            s[axis] = WALL;
            if axis == 0 && positive {
                // The +x wall in three pieces round a 1.2 × 2.2 m doorway at z = 0.
                let x = hi.x + WALL / 2.0;
                boxes.block(&walls, Vec3::new(x, 1.5, -1.4), Vec3::new(WALL, 3.4, 1.6));
                boxes.block(&walls, Vec3::new(x, 1.5, 1.4), Vec3::new(WALL, 3.4, 1.6));
                boxes.block(&walls, Vec3::new(x, 2.75, 0.0), Vec3::new(WALL, 0.9, 1.2));
                continue;
            }
            boxes.block(&walls, at, s);
        }
    }
    // Outside: a floor the light falls on, and the light.
    boxes.block(&walls, Vec3::new(5.0, -0.1, 0.0), Vec3::new(5.6, 0.2, 6.0));
    let light = boxes.spawn_at(Vec3::new(4.5, 2.5, 0.0), Quat::IDENTITY);
    let point = PointLight {
        intensity_lumens: 30_000.0,
        range: 20.0,
        shadows: Some(Default::default()),
        ..PointLight::default()
    };
    boxes.world.insert(light, point).unwrap();
    boxes.block(&walls, Vec3::new(2.1, 1.1, 0.0), Vec3::new(WALL, 2.2, 1.2))
}

#[test]
fn gi_responds_within_8_frames_after_a_door_opens() {
    let Some(mut r) = photon() else {
        return;
    };
    let mut boxes = Boxes::new();
    let door = door_scene(&mut boxes);
    let (eye, target) = (Vec3::new(-1.5, 2.6, 0.0), Vec3::new(0.0, 0.0, 0.0));
    for _ in 0..40 {
        boxes.frame(&mut r, eye, target);
    }
    let closed = gathered_centre(&mut r, 0.5);
    // Open the door: slide it out of the doorway.
    let t = concordia_scene::builtin::Transform {
        translation: Vec3::new(2.1, 1.1, 3.5),
        rotation: Quat::IDENTITY,
        scale: Vec3::new(WALL, 2.2, 1.2),
    };
    boxes.world.insert(door, t).unwrap();
    for _ in 0..8 {
        boxes.frame(&mut r, eye, target);
    }
    let after_8 = gathered_centre(&mut r, 0.5);
    for _ in 0..60 {
        boxes.frame(&mut r, eye, target);
    }
    let settled = gathered_centre(&mut r, 0.5);
    assert!(
        settled > 10.0 * closed.max(0.01),
        "the open door lets light in: {closed} → {settled}"
    );
    assert!(
        after_8 >= 0.7 * settled,
        "8 frames after the door opens the room has {after_8} of its {settled}"
    );
}

/// A room lit from low by its +x wall, so the floor's irradiance climbs steeply along x.
fn gradient_room(boxes: &mut Boxes) {
    let walls = boxes.material("wall", RHO, 0.0);
    room(
        boxes,
        &walls,
        Vec3::new(-3.0, 0.0, -2.0),
        Vec3::new(3.0, 3.0, 2.0),
    );
    let light = boxes.spawn_at(Vec3::new(2.7, 0.4, 0.0), Quat::IDENTITY);
    let point = PointLight {
        intensity_lumens: 8000.0,
        range: 20.0,
        ..PointLight::default()
    };
    boxes.world.insert(light, point).unwrap();
}

/// The gathered irradiance in 8 column bands of the view.
fn bands(r: &mut Renderer) -> Vec<f32> {
    let (texels, (w, h)) = r.read_screen_gi().expect("Photon gathered this frame");
    (0..8)
        .map(|b| {
            let (x0, x1) = (b * w / 8, (b + 1) * w / 8);
            let (mut sum, mut n) = (0.0, 0);
            for y in h / 4..3 * h / 4 {
                for x in x0..x1 {
                    sum += texels[(y * w + x) as usize][1];
                    n += 1;
                }
            }
            sum / n as f32
        })
        .collect()
}

#[test]
fn gather_history_follows_the_camera() {
    let (Some(mut moved), Some(mut reference)) = (photon(), photon()) else {
        return;
    };
    let mut boxes = Boxes::new();
    gradient_room(&mut boxes);
    // Looking straight down at the floor; the second view is 0.6 m along the gradient.
    let view = |dx: f32| (Vec3::new(dx, 2.8, 0.01), Vec3::new(dx, 0.0, 0.0));
    let (a, b) = (view(-0.6), view(0.0));
    for _ in 0..60 {
        boxes.frame(&mut moved, a.0, a.1);
        boxes.frame(&mut reference, b.0, b.1);
    }
    // One frame after the move, the history is the same floor's, not the same pixels'.
    boxes.frame(&mut moved, b.0, b.1);
    let (got, want) = (bands(&mut moved), bands(&mut reference));
    let (lo, hi) = want
        .iter()
        .fold((f32::INFINITY, 0.0f32), |(a, b), &v| (a.min(v), b.max(v)));
    assert!(
        hi > 2.0 * lo,
        "the floor has a gradient to follow: {want:?}"
    );
    for (k, (g, w)) in got.iter().zip(&want).enumerate() {
        assert!(
            (g - w).abs() <= 0.08 * w,
            "band {k}: {g} one frame after the move, {w} settled there"
        );
    }
}

/// Photon with a small atlas and lighting budget, so some cards find no room and some wait.
fn starved() -> Option<Renderer> {
    let device = crate::test_gpu::device()?;
    let mut r = Renderer::new(device, Box::new(crate::test_gpu::compiler())).unwrap();
    let mut settings = PhotonSettings::fast();
    settings.cache.atlas = 512;
    settings.light.budget = 1;
    r.plug_gi_technique(Box::new(PhotonTechnique::new(settings)));
    Some(r)
}

#[test]
fn gi_report_names_stale_and_missing_cards() {
    let (Some(mut healthy), Some(mut starved)) = (photon(), starved()) else {
        return;
    };
    let mut boxes = Boxes::new();
    let walls = boxes.material("wall", RHO, 0.0);
    room(
        &mut boxes,
        &walls,
        Vec3::new(-2.0, 0.0, -2.0),
        Vec3::new(2.0, 3.0, 2.0),
    );
    for _ in 0..40 {
        boxes.frame(&mut healthy, Vec3::new(0.0, 2.5, 0.3), Vec3::ZERO);
        boxes.frame(&mut starved, Vec3::new(0.0, 2.5, 0.3), Vec3::ZERO);
    }
    let ok = healthy.stats().gi.photon.expect("Photon reports");
    assert_eq!(ok.cards, 36, "six cards for each of six slabs: {ok:?}");
    assert_eq!(ok.captured, 36);
    assert!(ok.missing.is_empty() && ok.stale.is_empty(), "{ok:?}");
    assert!(ok.update_lag <= 1, "every card lit every frame: {ok:?}");
    assert!(
        ok.atlas_used > 0 && ok.atlas_used <= ok.atlas_texels,
        "{ok:?}"
    );
    let bad = starved.stats().gi.photon.expect("Photon reports");
    assert!(
        bad.cards < 36,
        "the 512² atlas holds only some cards: {bad:?}"
    );
    assert!(
        !bad.missing.is_empty(),
        "the slabs without room are named: {bad:?}"
    );
    assert!(
        bad.update_lag > 8,
        "one card lit a frame leaves the rest waiting: {bad:?}"
    );
    assert!(
        !bad.stale.is_empty(),
        "the slabs left waiting are named: {bad:?}"
    );
    for e in bad.missing.iter().chain(&bad.stale) {
        assert!(
            e.parse::<concordia_core::id::EntityId>().is_ok(),
            "an entity id: {e}"
        );
    }
}

/// A lamp almost touching the floor is brighter there than a 16-bit float holds. What the cards
/// store stays inside its range on every GPU: past it some store infinity, which never fades (M19).
#[test]
fn a_lamp_against_a_surface_stays_in_the_stored_range() {
    let Some(mut r) = photon() else {
        return;
    };
    let mut boxes = Boxes::new();
    let grey = boxes.material("grey", RHO, 0.0);
    room(&mut boxes, &grey, Vec3::ZERO, Vec3::new(4.0, 3.0, 4.0));
    let lamp = boxes.spawn_at(Vec3::new(2.0, 0.02, 2.0), Quat::IDENTITY);
    let light = PointLight {
        intensity_lumens: 5e6,
        range: 8.0,
        ..PointLight::default()
    };
    boxes.world.insert(lamp, light).unwrap();
    for _ in 0..60 {
        boxes.frame(&mut r, Vec3::new(2.0, 2.5, 3.5), Vec3::new(2.0, 0.0, 2.0));
    }
    let (texels, _) = r.read_screen_gi().expect("Photon gathered this frame");
    let mut stored: Vec<f32> = texels.iter().map(|t| t[1]).collect();
    let device = r.device().clone();
    let cache = r.surface_cache().expect("the technique's cache");
    for card in cache.cards() {
        for target in [CacheTarget::Radiance, CacheTarget::Indirect] {
            let texels = cache.read(device.as_ref(), target, card.rect).unwrap();
            stored.extend(texels.iter().map(|t| t[1]));
        }
    }
    let peak = stored.iter().copied().fold(0.0, f32::max);
    println!("the brightest stored light: {peak}");
    assert!(
        stored.iter().all(|l| l.is_finite() && *l <= 60_100.0),
        "{peak}"
    );
    assert!(peak > 50_000.0, "the lamp reaches the limit: {peak}");
}
