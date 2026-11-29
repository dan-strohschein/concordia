//! Photon as the GI technique (M9 9.6a): the gathered irradiance the forward pass reads, in rooms
//! of known answers: a furnace, a dark room with a glowing box, and a lit room beside a dark one.

use concordia_core::math::{Quat, Vec3};
use concordia_render_types::{candela, distance_window};

use super::technique::{PhotonSettings, PhotonTechnique};
use super::test_support::Boxes;
use crate::{PointLight, Renderer};

const RHO: f32 = 0.5;
const WALL: f32 = 0.2;

/// A renderer running Photon with settings that converge in a few dozen frames.
fn photon() -> Option<Renderer> {
    let device = crate::test_gpu::device()?;
    let mut r = Renderer::new(device, Box::new(crate::test_gpu::compiler())).unwrap();
    r.plug_gi_technique(Box::new(PhotonTechnique::new(PhotonSettings::fast())));
    Some(r)
}

/// A closed room inside `lo`..`hi` of slabs wearing `material` (overlapping at the edges).
fn room(boxes: &mut Boxes, material: &concordia_assets::AssetRef, lo: Vec3, hi: Vec3) {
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
fn gathered_centre(r: &mut Renderer, fraction: f32) -> f32 {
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
        boxes.frame(&mut r, Vec3::new(0.0, 2.5, 0.3), Vec3::new(0.0, 0.0, 0.0));
        if frame % 10 == 9 {
            last = gathered_centre(&mut r, 0.4);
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
