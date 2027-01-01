//! Draws without lit cards of their own (M7 7.0d): a hit on one sees about what it would with
//! them, lit by the sun where it is now.

use concordia_assets::AssetRef;
use concordia_core::id::EntityId;
use concordia_core::math::{Quat, Vec3};
use concordia_scene::builtin::Transform;

use super::card_lookup_tests::probe;
use super::surface_cache::SurfaceCacheSettings;
use super::technique::{PhotonSettings, PhotonTechnique};
use super::test_support::Boxes;
use super::tracer::{HardwareTracer, Ray};
use crate::{DirectionalLight, Renderer};

const SUN_LUX: f32 = 10_000.0;
const SIDE: f32 = 1.0;

/// Photon with a surface cache of `atlas` texels a side.
fn photon(atlas: u32) -> Option<Renderer> {
    let fast = PhotonSettings::fast();
    let cache = SurfaceCacheSettings {
        atlas,
        max_card: atlas.min(fast.cache.max_card) / 2,
        ..fast.cache
    };
    let technique = PhotonTechnique::new(PhotonSettings { cache, ..fast });
    let device = crate::test_gpu::device()?;
    let mut r = Renderer::new(device, Box::new(crate::test_gpu::compiler())).unwrap();
    r.plug_gi_technique(Box::new(technique));
    Some(r)
}

/// A floor under a slanting sun.
fn sunny() -> (Boxes, AssetRef) {
    let mut boxes = Boxes::new();
    let grey = boxes.material("grey", 0.6, 0.0);
    boxes.block(&grey, Vec3::new(0.0, -0.1, 0.0), Vec3::new(14.0, 0.2, 14.0));
    let dir = Vec3::new(-0.5, -1.0, -0.6).normalize();
    let sun = boxes.spawn_at(Vec3::ZERO, Quat::from_rotation_arc(Vec3::NEG_Z, dir));
    let light = DirectionalLight {
        illuminance_lux: SUN_LUX,
        ..DirectionalLight::default()
    };
    boxes.world.insert(sun, light).unwrap();
    (boxes, grey)
}

fn cube(boxes: &mut Boxes, material: &AssetRef, x: f32) -> EntityId {
    boxes.block(material, at(x), Vec3::splat(SIDE))
}

fn at(x: f32) -> Vec3 {
    Vec3::new(x, SIDE / 2.0, 0.0)
}

fn frames(boxes: &mut Boxes, r: &mut Renderer, n: u32) {
    for _ in 0..n {
        boxes.frame(r, Vec3::new(0.0, 6.0, 9.0), Vec3::ZERO);
    }
}

/// The light a hit sees on the cube at `x`: on its top, and on its side facing the sun (+z),
/// each with 1 when its own cards gave it, 2 when it is loose, 0 when nothing did.
fn seen(r: &mut Renderer, x: f32) -> [(f32, f32); 2] {
    let half = SIDE / 2.0;
    let points =
        [(Vec3::Y * half, Vec3::Y), (Vec3::Z * half, Vec3::Z)].map(|(p, n)| (at(x) + p, n));
    let (_, light) = probe::<4>(r, "card_light_probe", &points, 0.1);
    [light[0], light[1]].map(|l| (f32::from_bits(l[1]), f32::from_bits(l[3])))
}

fn assert_close(got: [(f32, f32); 2], want: [(f32, f32); 2], what: &str) {
    for ((got, kind), (want, _)) in got.iter().zip(&want) {
        assert_eq!(*kind, 2.0, "{what}: loose");
        assert!(
            (got - want).abs() <= 0.15 * want,
            "{what}: {got} where its own cards hold {want}"
        );
    }
}

#[test]
fn a_moving_draw_keeps_its_light() {
    let Some(mut r) = photon(1024) else {
        return;
    };
    let (mut boxes, grey) = sunny();
    let mover = cube(&mut boxes, &grey, 0.0);
    frames(&mut boxes, &mut r, 24);
    let still = seen(&mut r, 0.0);
    assert!(
        still.iter().all(|(l, kind)| *l > 100.0 && *kind == 1.0),
        "{still:?}"
    );
    let mut x = 0.0;
    for _ in 0..4 {
        x += 0.02;
        boxes.world.get_mut::<Transform>(mover).unwrap().translation = at(x);
        frames(&mut boxes, &mut r, 1);
        assert_close(seen(&mut r, x), still, "moving");
    }
    frames(&mut boxes, &mut r, 24);
    assert!(
        seen(&mut r, x).iter().all(|(_, kind)| *kind == 1.0),
        "its own again at rest"
    );
}

#[test]
fn a_draw_without_atlas_space_is_lit_where_it_is() {
    let Some(mut r) = photon(256) else {
        return;
    };
    let (mut boxes, grey) = sunny();
    let (first, last) = (-4.0, 4.0);
    cube(&mut boxes, &grey, first);
    // Enough between them to fill the atlas.
    for i in 0..12 {
        let back = Vec3::new(i as f32 - 6.0, 0.5, -5.0);
        boxes.block(&grey, back, Vec3::splat(SIDE));
    }
    cube(&mut boxes, &grey, last);
    // Two of a look nothing else has: the first gets a small sample, which the second reads.
    let other = boxes.material("other", 0.3, 0.0);
    cube(&mut boxes, &other, 6.0);
    cube(&mut boxes, &other, 2.0);
    frames(&mut boxes, &mut r, 24);
    let owner = seen(&mut r, first);
    assert!(
        owner.iter().all(|(l, kind)| *l > 100.0 && *kind == 1.0),
        "{owner:?}"
    );
    assert_close(seen(&mut r, last), owner, "borrowing");
    let half = owner.map(|(l, kind)| (l / 2.0, kind));
    let sample = seen(&mut r, 6.0);
    for ((got, kind), (want, _)) in sample.iter().zip(&half) {
        assert_eq!(*kind, 1.0, "a sample of its own: {sample:?}");
        assert!((got - want).abs() <= 0.15 * want, "{got}, not {want}");
    }
    assert_close(seen(&mut r, 2.0), half, "reading the sample");
    // A roof over the last one: its sun goes, though the cards it reads are in the sun.
    boxes.block(
        &other,
        Vec3::new(last + 1.0, 3.0, 1.0),
        Vec3::new(4.0, 0.2, 4.0),
    );
    frames(&mut boxes, &mut r, 24);
    let [(top, _), _] = seen(&mut r, last);
    assert!(
        top < 0.25 * owner[0].0,
        "in shadow: {top} of {}",
        owner[0].0
    );
}

/// A new draw's cards come within frames, so its rough light never reaches the gathers, which
/// would blend it in for several more.
#[test]
fn a_new_draw_waits_for_its_own_cards() {
    let Some(mut r) = photon(1024) else {
        return;
    };
    let (mut boxes, grey) = sunny();
    cube(&mut boxes, &grey, 0.0);
    frames(&mut boxes, &mut r, 24);
    cube(&mut boxes, &grey, 3.0);
    for frame in 1..=24 {
        frames(&mut boxes, &mut r, 1);
        let got = seen(&mut r, 3.0);
        assert!(got.iter().all(|(_, kind)| *kind != 2.0), "{frame}: {got:?}");
    }
    let settled = seen(&mut r, 3.0);
    assert!(settled.iter().all(|(_, kind)| *kind == 1.0), "{settled:?}");
}

/// A round dark housing with a glowing block sealed inside, both without atlas space: a ray that
/// hits the housing sees the housing, though the block's box is nearer than the housing's own.
#[test]
fn a_ray_sees_what_it_hit_not_what_is_hidden_inside() {
    const GLOW: f32 = 1000.0;
    let Some(mut r) = photon(256) else {
        return;
    };
    if !r.device().caps().ray_tracing {
        return;
    }
    let mut boxes = Boxes::new();
    let grey = boxes.material("grey", 0.6, 0.0);
    // Enough to fill the atlas.
    for i in 0..14 {
        let back = Vec3::new(i as f32 * 1.5 - 10.0, 0.5, -5.0);
        boxes.block(&grey, back, Vec3::splat(SIDE));
    }
    let housing = boxes.material("housing", 0.3, 0.0);
    let bulb = boxes.material("bulb", 0.0, GLOW);
    boxes.shape("builtin:mesh/sphere", &housing, at(0.0), Vec3::splat(SIDE));
    boxes.block(&bulb, at(0.0), Vec3::splat(0.56 * SIDE));
    boxes.block(&bulb, at(3.0), Vec3::splat(SIDE));
    frames(&mut boxes, &mut r, 24);
    let scene = r.surface_cache().unwrap().trace_scene().unwrap();
    let device = r.device().clone();
    let tracer = HardwareTracer::new(device.as_ref(), &crate::test_gpu::compiler()).unwrap();
    let rays = [0.3, 3.0].map(|x| Ray::new(at(x) + Vec3::Z * 3.0, Vec3::NEG_Z, 10.0));
    let hits = tracer.trace(device.as_ref(), &scene, &rays).unwrap();
    assert!(
        (hits[0][3] - 2.6).abs() < 0.05 && (hits[1][3] - 2.5).abs() < 0.05,
        "{hits:?}"
    );
    assert!(hits[1][0] > 0.9 * GLOW, "the bare bulb glows: {hits:?}");
    assert!(hits[0][0] < 0.1 * GLOW, "the housing hides it: {hits:?}");
}
