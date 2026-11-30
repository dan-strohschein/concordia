//! The tracing pipeline (M9 9.5a): the tracer chain chosen from the device's caps, and the
//! distance-field tracer's hits lit from the surface cache, its misses from the sky.

use concordia_core::math::{Quat, Vec3};
use concordia_photon::clipmap::ClipmapSettings;
use concordia_render_types::{candela, distance_window};
use concordia_rhi::{CapsMask, RhiCaps};

use super::card_light::CardLightSettings;
use super::test_support::{Boxes, renderer_with_clip, renderer_with_sky};
use super::tracer::{HardwareTracer, Ray, SdfTracer, TRACE_MISS, Tracer, TracerKind, chain};
use crate::PointLight;

#[test]
fn tracer_choice_follows_caps() {
    let full = RhiCaps {
        ray_tracing: true,
        hw_ray_tracing: true,
        ..crate::test_gpu::caps()
    };
    assert_eq!(chain(&full), [TracerKind::Screen, TracerKind::Hardware]);
    let software_rt = RhiCaps {
        hw_ray_tracing: false,
        ..full.clone()
    };
    assert_eq!(
        chain(&software_rt),
        [TracerKind::Screen, TracerKind::Sdf],
        "ray queries that run in software lose to the distance field"
    );
    let masked = full.masked(&CapsMask {
        ray_tracing: true,
        ..CapsMask::default()
    });
    assert_eq!(chain(&masked), [TracerKind::Screen, TracerKind::Sdf]);
    assert_eq!(
        chain(&crate::test_gpu::caps()),
        [TracerKind::Screen, TracerKind::Sdf]
    );
}

const ALBEDO: f32 = 0.6;
const LIGHT_AT: Vec3 = Vec3::new(-1.0, 2.5, 1.0);
const LUMENS: f32 = 3000.0;
const RANGE: f32 = 15.0;
const GLOW: f32 = 4.0;
const GLOW_AT: Vec3 = Vec3::new(1.5, 0.5, -1.0);
/// Beyond the finest clipmap level (±8 m round the camera) but within the next.
const FAR_AT: Vec3 = Vec3::new(0.0, 1.0, -11.0);
/// The sky's SH9: a uniform sky of this radiance (DC only).
const SKY: f32 = 0.5;

/// A grey ground lit by a point light, a glowing box, a far box, and a uniform sky.
fn scene(boxes: &mut Boxes) {
    let grey = boxes.material("grey", ALBEDO, 0.0);
    let glow = boxes.material("glow", 0.0, GLOW);
    boxes.block(&grey, Vec3::new(0.0, -0.1, 0.0), Vec3::new(8.0, 0.2, 8.0));
    boxes.block(&glow, GLOW_AT, Vec3::splat(1.0));
    boxes.block(&glow, FAR_AT, Vec3::splat(2.0));
    let light = boxes.spawn_at(LIGHT_AT, Quat::IDENTITY);
    let point = PointLight {
        intensity_lumens: LUMENS,
        range: RANGE,
        ..PointLight::default()
    };
    boxes.world.insert(light, point).unwrap();
}

/// A uniform sky of radiance `SKY` as SH9 irradiance: E = π L in the DC term (c₀ · 0.282095).
fn sky() -> [Vec3; 9] {
    let mut sh = [Vec3::ZERO; 9];
    sh[0] = Vec3::splat(SKY * std::f32::consts::PI / 0.282_095);
    sh
}

/// The scene settled: direct light only, everything captured and lit; the renderer.
fn settled() -> Option<crate::Renderer> {
    let mut r = renderer_with_sky(
        CardLightSettings {
            rays: 0,
            budget: u64::MAX,
            ..CardLightSettings::default()
        },
        Some(sky()),
    )?;
    let mut boxes = Boxes::new();
    scene(&mut boxes);
    for _ in 0..4 {
        boxes.frame(&mut r, Vec3::new(0.0, 2.0, 4.0), Vec3::ZERO);
    }
    Some(r)
}

fn trace(r: &mut crate::Renderer, rays: &[Ray]) -> Vec<[f32; 4]> {
    let device = r.device().clone();
    let cache = r.surface_cache().expect("the technique's cache");
    let scene = cache.trace_scene().expect("lit this frame");
    let tracer = SdfTracer::new(device.as_ref(), &crate::test_gpu::compiler()).unwrap();
    assert_eq!(tracer.kind(), TracerKind::Sdf);
    tracer.trace(device.as_ref(), &scene, rays).unwrap()
}

#[test]
fn hit_lighting_reads_the_card_under_the_hit() {
    let Some(mut r) = settled() else {
        return;
    };
    // Down onto the ground away from the box, and into the glowing box's faces.
    let ground: Vec<Vec3> = (0..16)
        .map(|i| Vec3::new(-3.0 + 0.3 * (i % 4) as f32, 0.0, 0.5 + 0.4 * (i / 4) as f32))
        .collect();
    let mut rays: Vec<Ray> = ground
        .iter()
        .map(|p| {
            Ray::new(
                *p + Vec3::new(0.2, 1.5, 0.1),
                (*p - (*p + Vec3::new(0.2, 1.5, 0.1))).normalize(),
                5.0,
            )
        })
        .collect();
    for d in [Vec3::X, Vec3::NEG_X, Vec3::Z, Vec3::NEG_Z, Vec3::Y] {
        rays.push(Ray::new(GLOW_AT + d * 2.5, -d, 5.0));
    }
    let hits = trace(&mut r, &rays);
    for (p, h) in ground.iter().zip(&hits) {
        assert!(h[3] > 0.0, "the ground at {p}: {h:?}");
        let to = LIGHT_AT - *p;
        let e = candela(LUMENS) * distance_window(to.length_squared(), RANGE) * to.normalize().y;
        let want = ALBEDO / std::f32::consts::PI * e;
        assert!(
            (h[1] - want).abs() <= 0.08 * want,
            "the ground at {p}: hit radiance {}, its card's {want}",
            h[1]
        );
    }
    for h in &hits[ground.len()..] {
        assert!((h[3] - 2.0).abs() < 0.2, "the box's face 2 m away: {h:?}");
        assert!(
            h[..3].iter().all(|c| (c - GLOW).abs() <= 0.05 * GLOW),
            "the glowing box's white emission: {h:?}"
        );
    }
}

#[test]
fn missing_rays_fall_back_to_sky_and_far_field() {
    let Some(mut r) = settled() else {
        return;
    };
    let rays = [
        // Up into the sky.
        Ray::new(
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(0.1, 1.0, 0.2).normalize(),
            100.0,
        ),
        // Out past everything, level with the ground.
        Ray::new(
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(1.0, 0.05, 0.3).normalize(),
            100.0,
        ),
        // To the far box, beyond the finest level.
        Ray::new(Vec3::new(0.0, 1.0, 0.0), Vec3::NEG_Z, 100.0),
        // Short of the far box: a miss within its reach.
        Ray::new(Vec3::new(0.0, 1.0, 0.0), Vec3::NEG_Z, 5.0),
    ];
    let hits = trace(&mut r, &rays);
    for h in [hits[0], hits[1], hits[3]] {
        assert_eq!(h[3], TRACE_MISS, "{h:?}");
        assert!(
            (h[0] - SKY).abs() <= 0.02 * SKY,
            "the sky's radiance: {h:?}"
        );
    }
    let far = hits[2];
    let want = (FAR_AT.z + 1.0).abs();
    assert!(
        (far[3] - want).abs() < 0.5,
        "the far box is hit about {want} m away: {far:?}"
    );
    assert!(
        (far[0] - GLOW).abs() <= 0.1 * GLOW,
        "lit from its cards: {far:?}"
    );
}

/// Rays from three points in 64 directions each (a Fibonacci sphere).
fn probe_rays() -> Vec<Ray> {
    let origins = [
        Vec3::new(0.0, 1.0, 0.0),
        Vec3::new(-2.0, 0.6, 2.0),
        Vec3::new(2.5, 2.0, 1.5),
    ];
    let golden = std::f32::consts::PI * (3.0 - 5f32.sqrt());
    origins
        .iter()
        .flat_map(|o| {
            (0..64).map(move |i| {
                let y = 1.0 - 2.0 * (i as f32 + 0.5) / 64.0;
                let r = (1.0 - y * y).sqrt();
                let a = golden * i as f32;
                Ray::new(*o, Vec3::new(r * a.cos(), y, r * a.sin()), 30.0)
            })
        })
        .collect()
}

#[test]
fn software_and_hardware_tracers_agree_on_hit_distance() {
    let Some(mut r) = settled() else {
        return;
    };
    let device = r.device().clone();
    if !device.caps().ray_tracing {
        eprintln!("no ray queries on this device: skipped");
        return;
    }
    let rays = probe_rays();
    let soft = trace(&mut r, &rays);
    let scene = r.surface_cache().unwrap().trace_scene().unwrap();
    let hard = HardwareTracer::new(device.as_ref(), &crate::test_gpu::compiler())
        .unwrap()
        .trace(device.as_ref(), &scene, &rays)
        .unwrap();
    assert_ne!(scene.tlas, u32::MAX, "the scene has a top level");
    let voxel = ClipmapSettings::default().voxel;
    let (mut hits, mut disagree) = (0, 0);
    for ((ray, s), h) in rays.iter().zip(&soft).zip(&hard) {
        match (s[3] >= 0.0, h[3] >= 0.0) {
            (true, true) => {
                // Within the field's precision at the hit's level (it doubles per level).
                let level_voxel = voxel * if s[3] > 8.0 { 2.0 } else { 1.0 };
                assert!(
                    (s[3] - h[3]).abs() <= 1.5 * level_voxel,
                    "{ray:?}: field {}, hardware {}",
                    s[3],
                    h[3]
                );
                hits += 1;
            }
            (false, false) => {}
            // Grazing rays may part ways within a voxel of an edge.
            _ => disagree += 1,
        }
    }
    // About a third of the rays: half go up into the sky, many leave the 8 m ground.
    assert!(hits > 50, "{hits} rays hit in both");
    assert!(
        disagree * 20 <= rays.len(),
        "{disagree} of {} rays disagree on hitting",
        rays.len()
    );
}

/// On the default clipmap's coarsest level (±64 m round the camera; 1 m voxels, past ±32 m).
const COARSE_AT: Vec3 = Vec3::new(0.0, 2.0, -45.0);
const COARSE_SIZE: f32 = 6.0;
/// Beyond every level of the default clipmap (off the line to the coarse box).
const BEYOND_AT: Vec3 = Vec3::new(40.0, 4.0, -150.0);
const BEYOND_SIZE: f32 = 20.0;

/// The ground, a glowing box on the coarsest level and one beyond the clipmap, under the uniform
/// sky, settled on the default clipmap (four levels); and the coarsest level's voxel.
fn far_settled() -> Option<(crate::Renderer, f32)> {
    let clip = ClipmapSettings::default();
    let voxel = clip.voxel * 2f32.powi(clip.levels as i32 - 1);
    let mut r = renderer_with_clip(
        CardLightSettings {
            rays: 0,
            budget: u64::MAX,
            ..CardLightSettings::default()
        },
        Some(sky()),
        clip,
    )?;
    let mut boxes = Boxes::new();
    let grey = boxes.material("grey", ALBEDO, 0.0);
    let glow = boxes.material("glow", 0.0, GLOW);
    boxes.block(&grey, Vec3::new(0.0, -0.1, 0.0), Vec3::new(8.0, 0.2, 8.0));
    boxes.block(&glow, COARSE_AT, Vec3::splat(COARSE_SIZE));
    boxes.block(&glow, BEYOND_AT, Vec3::splat(BEYOND_SIZE));
    for _ in 0..4 {
        boxes.frame(&mut r, Vec3::new(0.0, 2.0, 4.0), Vec3::new(0.0, 1.0, -10.0));
    }
    Some((r, voxel))
}

/// Each world tracer the device has: the distance field, and ray queries where it has them.
fn world_traces(r: &mut crate::Renderer, rays: &[Ray]) -> Vec<(TracerKind, Vec<[f32; 4]>)> {
    let device = r.device().clone();
    let scene = r.surface_cache().unwrap().trace_scene().unwrap();
    let mut out = vec![(TracerKind::Sdf, trace(r, rays))];
    if device.caps().ray_tracing {
        let hard = HardwareTracer::new(device.as_ref(), &crate::test_gpu::compiler())
            .unwrap()
            .trace(device.as_ref(), &scene, rays)
            .unwrap();
        out.push((TracerKind::Hardware, hard));
    }
    out
}

/// A ray from 1 m over the ground's middle to the near face's middle of a box at `at`.
fn ray_to(at: Vec3) -> Ray {
    let o = Vec3::new(0.0, 1.0, 0.0);
    Ray::new(o, at - o, 1000.0)
}

/// The distance from 1 m over the ground's middle to the near face (+Z) of a box of `size` at
/// `at`, along [`ray_to`].
fn face_distance(at: Vec3, size: f32) -> f32 {
    let o = Vec3::new(0.0, 1.0, 0.0);
    let d = (at - o).normalize();
    (at.z + size / 2.0 - o.z) / d.z
}

/// A glowing box on the clipmap's coarsest level, seen by every world tracer: hit within one and
/// a half of that level's voxels and lit from its cards.
#[test]
fn far_field_hits_are_lit_from_the_coarse_level() {
    let Some((mut r, voxel)) = far_settled() else {
        return;
    };
    let want = face_distance(COARSE_AT, COARSE_SIZE);
    for (kind, hits) in world_traces(&mut r, &[ray_to(COARSE_AT)]) {
        let h = hits[0];
        assert!(
            (h[3] - want).abs() <= 1.5 * voxel,
            "{kind:?}: the coarse box is hit about {want} m away: {h:?}"
        );
        assert!(
            h[..3].iter().all(|c| (c - GLOW).abs() <= 0.1 * GLOW),
            "{kind:?}: lit from its cards: {h:?}"
        );
    }
}

/// A glowing box beyond the clipmap, seen by every world tracer: hit within one and a half of the
/// coarsest level's voxels and lit from its cards; a ray passing beside it still sees the sky.
#[test]
fn rays_beyond_the_clipmap_reach_far_geometry() {
    let Some((mut r, voxel)) = far_settled() else {
        return;
    };
    let want = face_distance(BEYOND_AT, BEYOND_SIZE);
    let rays = [
        ray_to(BEYOND_AT),
        ray_to(BEYOND_AT + Vec3::new(3.0 * BEYOND_SIZE, 0.0, 0.0)),
    ];
    for (kind, hits) in world_traces(&mut r, &rays) {
        let (far, beside) = (hits[0], hits[1]);
        assert!(
            (far[3] - want).abs() <= 1.5 * voxel,
            "{kind:?}: the far box is hit about {want} m away: {far:?}"
        );
        assert!(
            far[..3].iter().all(|c| (c - GLOW).abs() <= 0.1 * GLOW),
            "{kind:?}: lit from its cards: {far:?}"
        );
        assert_eq!(
            beside[3], TRACE_MISS,
            "{kind:?}: beside it, the sky: {beside:?}"
        );
        assert!(
            (beside[0] - SKY).abs() <= 0.02 * SKY,
            "{kind:?}: the sky's radiance: {beside:?}"
        );
    }
}
