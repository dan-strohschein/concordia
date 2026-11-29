//! Direct light into the cards (M9 9.4a) against the same lights evaluated on the CPU: the sun
//! and a point light over a ground slab, a box casting shadows on it.

use concordia_core::id::EntityId;
use concordia_core::math::{Mat4, Quat, Vec3, Vec4};
use concordia_photon::clipmap::ClipmapSettings;
use concordia_render_types::{candela, distance_window};

use super::card_light::RadiositySettings;
use super::surface_cache::CacheTarget;
use super::test_support::{Boxes, renderer};
use crate::{DirectionalLight, PointLight, Renderer};

const ALBEDO: f32 = 0.6;
const LIGHT_AT: Vec3 = Vec3::new(0.5, 2.6, 0.3);
const LUMENS: f32 = 3000.0;
const RANGE: f32 = 12.0;
const SUN_LUX: f32 = 3.0;
const OCCLUDER: (Vec3, f32) = (Vec3::new(0.0, 1.0, 0.0), 0.3);

fn sun_dir() -> Vec3 {
    Vec3::new(-0.3, -1.0, -0.4).normalize()
}

/// The ground, the box, the point light and the sun; the ground's entity.
fn scene(boxes: &mut Boxes) -> EntityId {
    let grey = boxes.material("grey", ALBEDO, 0.0);
    let ground = boxes.block(&grey, Vec3::new(0.0, -0.1, 0.0), Vec3::new(6.0, 0.2, 6.0));
    boxes.block(&grey, OCCLUDER.0, Vec3::splat(OCCLUDER.1 * 2.0));
    let light = boxes.spawn_at(LIGHT_AT, Quat::IDENTITY);
    let point = PointLight {
        intensity_lumens: LUMENS,
        range: RANGE,
        shadows: Some(Default::default()),
        ..PointLight::default()
    };
    boxes.world.insert(light, point).unwrap();
    let sun = boxes.spawn_at(Vec3::ZERO, Quat::from_rotation_arc(Vec3::NEG_Z, sun_dir()));
    let d = DirectionalLight {
        illuminance_lux: SUN_LUX,
        shadows: None,
        ..Default::default()
    };
    boxes.world.insert(sun, d).unwrap();
    ground
}

/// Direct light alone: no radiosity.
fn direct_only() -> Option<Renderer> {
    renderer(RadiositySettings {
        rays: 0,
        ..RadiositySettings::default()
    })
}

/// Whether the ray from `o` along `d` (unit) meets the occluder cube grown by `grow` before `t`.
fn occluded(o: Vec3, d: Vec3, t: f32, grow: f32) -> bool {
    let half = Vec3::splat(OCCLUDER.1 + grow);
    let (lo, hi) = (OCCLUDER.0 - half, OCCLUDER.0 + half);
    let inv = d.recip();
    let (a, b) = ((lo - o) * inv, (hi - o) * inv);
    let near = a.min(b).max_element().max(0.0);
    let far = a.max(b).min_element().min(t);
    near <= far
}

/// The CPU's irradiance at `p` on the ground (normal +Y), and whether a shadow ray's answer is
/// the same with the occluder grown and shrunk by `margin` (else the texel is on an edge).
fn cpu_irradiance(p: Vec3, margin: f32) -> Option<f32> {
    let n = Vec3::Y;
    let mut e = 0.0;
    let to_sun = -sun_dir();
    let (lit_in, lit_out) = (
        !occluded(p, to_sun, f32::INFINITY, -margin),
        !occluded(p, to_sun, f32::INFINITY, margin),
    );
    if lit_in != lit_out {
        return None;
    }
    if lit_in {
        e += SUN_LUX * n.dot(to_sun);
    }
    let to_light = LIGHT_AT - p;
    let (d2, l) = (to_light.length_squared(), to_light.normalize());
    let dist = to_light.length();
    let (lit_in, lit_out) = (
        !occluded(p, l, dist, -margin),
        !occluded(p, l, dist, margin),
    );
    if lit_in != lit_out {
        return None;
    }
    if lit_in {
        e += candela(LUMENS) * distance_window(d2, RANGE) * n.dot(l);
    }
    Some(e)
}

#[test]
fn card_direct_lighting_matches_forward_shading() {
    let Some(mut r) = direct_only() else {
        return;
    };
    let mut boxes = Boxes::new();
    let ground = scene(&mut boxes);
    for _ in 0..3 {
        boxes.frame(&mut r, Vec3::new(0.0, 3.0, 5.0), Vec3::ZERO);
    }
    let device = r.device().clone();
    let cache = r.surface_cache().expect("the technique's cache");
    let top = cache
        .cards()
        .into_iter()
        .find(|c| c.entity == ground && c.card.facing.axis == 1 && c.card.facing.positive)
        .expect("the ground's top card");
    assert!(top.captured, "captured: {top:?}");
    let depth = cache
        .read(device.as_ref(), CacheTarget::Normal, top.rect)
        .unwrap();
    let radiance = cache
        .read(device.as_ref(), CacheTarget::Radiance, top.rect)
        .unwrap();
    let inv = top.inv_view_proj;
    let (w, h) = (top.rect.width, top.rect.height);
    let margin = 3.0 * ClipmapSettings::default().voxel;
    let (mut lit, mut shadowed) = (0, 0);
    for y in 0..h {
        for x in 0..w {
            let i = (y * w + x) as usize;
            let [_, _, d, covered] = depth[i];
            if covered < 0.5 {
                continue;
            }
            let ndc = Vec4::new(
                (x as f32 + 0.5) / w as f32 * 2.0 - 1.0,
                1.0 - (y as f32 + 0.5) / h as f32 * 2.0,
                1.0 - d,
                1.0,
            );
            let p = world_point(&inv, ndc);
            let Some(e) = cpu_irradiance(p, margin) else {
                continue;
            };
            let want = ALBEDO / std::f32::consts::PI * e;
            let got = radiance[i][1];
            assert!(
                (got - want).abs() <= 0.05 * want + 2e-3,
                "texel {x},{y} at {p}: card {got}, CPU {want}"
            );
            // The point light gives some 35 lux here; without it only the sun's 3 remain.
            if e < 10.0 {
                shadowed += 1;
            } else {
                lit += 1;
            }
        }
    }
    assert!(lit > 500 && shadowed > 20, "lit {lit}, shadowed {shadowed}");
}

fn world_point(inv: &Mat4, ndc: Vec4) -> Vec3 {
    let h = *inv * ndc;
    h.truncate() / h.w
}
