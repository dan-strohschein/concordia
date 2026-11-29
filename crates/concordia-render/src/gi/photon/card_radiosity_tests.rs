//! Radiosity in the surface cache (M9 9.4b): a closed room of six slabs, as a furnace (every wall
//! emitting, so the radiance must settle at Le / (1 − ρ) and never pass it) and lit by a point
//! light (the floor's gathered irradiance against a CPU path tracer of the same box).

use concordia_core::id::EntityId;
use concordia_core::math::{Mat4, Quat, Vec3, Vec4};
use concordia_render_types::{candela, distance_window};

use super::card_light::RadiositySettings;
use super::surface_cache::{CacheTarget, CachedCard};
use super::test_support::{Boxes, renderer};
use crate::{PointLight, Renderer};

const RHO: f32 = 0.5;
/// The room's inside.
const LO: Vec3 = Vec3::new(-2.0, 0.0, -2.0);
const HI: Vec3 = Vec3::new(2.0, 3.0, 2.0);
const WALL: f32 = 0.2;
const EYE: Vec3 = Vec3::new(0.0, 1.5, 1.5);
const LIGHT_AT: Vec3 = Vec3::new(0.0, 2.5, 0.0);
const LUMENS: f32 = 4000.0;
const RANGE: f32 = 20.0;

fn settings() -> RadiositySettings {
    RadiositySettings {
        rays: 4,
        floor: 0.1,
    }
}

/// The room's six slabs (overlapping at the edges, so it is closed), each wearing `material`;
/// their entities with the direction facing into the room.
fn room(boxes: &mut Boxes, emission: f32) -> Vec<(EntityId, usize, bool)> {
    let m = boxes.material("wall", RHO, emission);
    let (c, size) = ((LO + HI) / 2.0, HI - LO + Vec3::splat(2.0 * WALL));
    let mut walls = Vec::new();
    for axis in 0..3 {
        for positive in [false, true] {
            let mut at = c;
            at[axis] = if positive {
                HI[axis] + WALL / 2.0
            } else {
                LO[axis] - WALL / 2.0
            };
            let mut s = size;
            s[axis] = WALL;
            // The slab on the positive side faces into the room along the negative axis.
            walls.push((boxes.block(&m, at, s), axis, !positive));
        }
    }
    walls
}

/// The cards facing into the room.
fn inner_cards(r: &mut Renderer, walls: &[(EntityId, usize, bool)]) -> Vec<CachedCard> {
    let cache = r.surface_cache().expect("the technique's cache");
    cache
        .cards()
        .into_iter()
        .filter(|c| {
            walls.iter().any(|&(e, axis, positive)| {
                c.entity == e && c.card.facing.axis == axis && c.card.facing.positive == positive
            })
        })
        .collect()
}

/// `target`'s texels of `card` at least `inset` of its side from every edge.
fn inner_texels(
    r: &mut Renderer,
    card: &CachedCard,
    target: CacheTarget,
    inset: f32,
) -> Vec<[f32; 4]> {
    let device = r.device().clone();
    let cache = r.surface_cache().expect("the technique's cache");
    let all = cache.read(device.as_ref(), target, card.rect).unwrap();
    let (w, h) = (card.rect.width, card.rect.height);
    let (mx, my) = ((w as f32 * inset) as u32, (h as f32 * inset) as u32);
    (my..h - my)
        .flat_map(|y| (mx..w - mx).map(move |x| (y * w + x) as usize))
        .map(|i| all[i])
        .collect()
}

#[test]
fn card_lighting_furnace_has_no_energy_gain() {
    let Some(mut r) = renderer(settings()) else {
        return;
    };
    let mut boxes = Boxes::new();
    let walls = room(&mut boxes, 1.0);
    let limit = 1.0 / (1.0 - RHO);
    let mut last = 0.0;
    for frame in 0..100 {
        boxes.frame(&mut r, EYE, Vec3::ZERO);
        if frame % 20 != 19 {
            continue;
        }
        let cards = inner_cards(&mut r, &walls);
        assert_eq!(cards.len(), 6, "one card into the room per wall");
        let (mut sum, mut n) = (0.0, 0);
        for card in &cards {
            for t in inner_texels(&mut r, card, CacheTarget::Radiance, 0.15) {
                assert!(
                    t[1] <= limit * 1.05,
                    "frame {frame}: radiance {} over Le / (1 − ρ) = {limit}",
                    t[1]
                );
                sum += t[1];
                n += 1;
            }
        }
        last = sum / n as f32;
    }
    assert!(
        (last - limit).abs() <= 0.1 * limit,
        "settled at {last}, not Le / (1 − ρ) = {limit}"
    );
}

/// The box's inside face a ray from `x` along `d` leaves through: the distance and the inward
/// normal.
fn exit(x: Vec3, d: Vec3) -> (f32, Vec3) {
    let mut best = (f32::INFINITY, Vec3::ZERO);
    for axis in 0..3 {
        if d[axis] == 0.0 {
            continue;
        }
        let wall = if d[axis] > 0.0 { HI[axis] } else { LO[axis] };
        let t = (wall - x[axis]) / d[axis];
        if t > 0.0 && t < best.0 {
            let mut n = Vec3::ZERO;
            n[axis] = -d[axis].signum();
            best = (t, n);
        }
    }
    best
}

/// The point light's irradiance at `y` with normal `n` (nothing inside the room blocks it).
fn direct(y: Vec3, n: Vec3) -> f32 {
    let to = LIGHT_AT - y;
    candela(LUMENS) * distance_window(to.length_squared(), RANGE) * n.dot(to.normalize()).max(0.0)
}

/// A cosine-weighted direction about `n` from two uniforms.
fn cosine(n: Vec3, u1: f32, u2: f32) -> Vec3 {
    let t = if n.y.abs() < 0.999 {
        Vec3::Y.cross(n).normalize()
    } else {
        Vec3::X
    };
    let b = n.cross(t);
    let (r, phi) = (u1.sqrt(), std::f32::consts::TAU * u2);
    (t * r * phi.cos() + b * r * phi.sin() + n * (1.0 - u1).max(0.0).sqrt()).normalize()
}

/// The indirect irradiance at `x` (normal `n`) by path tracing the box: Σ ρᵏ E_direct(yₖ) along
/// cosine-weighted paths, averaged.
fn path_traced(x: Vec3, n: Vec3, paths: u32) -> f32 {
    let mut state = 0x9e37_79b9_u32 ^ x.x.to_bits() ^ x.z.to_bits().rotate_left(7);
    let mut uniform = || {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        (state >> 8) as f32 / 16_777_216.0
    };
    let mut total = 0.0;
    for _ in 0..paths {
        let (mut p, mut normal, mut weight) = (x, n, 1.0);
        for _ in 0..12 {
            let d = cosine(normal, uniform(), uniform());
            let (t, wall) = exit(p, d);
            p += d * t;
            normal = wall;
            weight *= RHO;
            total += weight * direct(p, normal);
        }
    }
    total / paths as f32
}

#[test]
fn radiosity_converges_to_path_traced_irradiance_in_a_box_room() {
    let Some(mut r) = renderer(settings()) else {
        return;
    };
    let mut boxes = Boxes::new();
    let walls = room(&mut boxes, 0.0);
    let light = boxes.spawn_at(LIGHT_AT, Quat::IDENTITY);
    let point = PointLight {
        intensity_lumens: LUMENS,
        range: RANGE,
        ..PointLight::default()
    };
    boxes.world.insert(light, point).unwrap();
    for _ in 0..100 {
        boxes.frame(&mut r, EYE, Vec3::ZERO);
    }
    let floor = inner_cards(&mut r, &walls)
        .into_iter()
        .find(|c| c.card.facing.axis == 1 && c.card.facing.positive)
        .expect("the floor's card");
    let device = r.device().clone();
    let cache = r.surface_cache().expect("the technique's cache");
    let depth = cache
        .read(device.as_ref(), CacheTarget::Normal, floor.rect)
        .unwrap();
    let indirect = cache
        .read(device.as_ref(), CacheTarget::Indirect, floor.rect)
        .unwrap();
    let (w, h) = (floor.rect.width, floor.rect.height);
    // Patches of 9 × 9 texels round points on the floor, away from the walls.
    for (fx, fz) in [
        (0.5, 0.5),
        (0.3, 0.35),
        (0.7, 0.6),
        (0.35, 0.7),
        (0.65, 0.3),
    ] {
        let (cx, cy) = ((fx * w as f32) as i32, (fz * h as f32) as i32);
        let (mut sum, mut n, mut at) = (0.0, 0, Vec3::ZERO);
        for dy in -4..=4 {
            for dx in -4..=4 {
                let (x, y) = ((cx + dx) as u32, (cy + dy) as u32);
                let i = (y * w + x) as usize;
                sum += indirect[i][1];
                n += 1;
                at += texel_point(&floor.inv_view_proj, x, y, (w, h), depth[i][2]);
            }
        }
        let (gpu, at) = (sum / n as f32, at / n as f32);
        let cpu = path_traced(Vec3::new(at.x, 0.0, at.z), Vec3::Y, 20_000);
        assert!(
            (gpu - cpu).abs() <= 0.15 * cpu,
            "floor at {at}: radiosity {gpu}, path traced {cpu}"
        );
    }
}

/// The world point of a card texel.
fn texel_point(inv: &Mat4, x: u32, y: u32, (w, h): (u32, u32), depth: f32) -> Vec3 {
    let ndc = Vec4::new(
        (x as f32 + 0.5) / w as f32 * 2.0 - 1.0,
        1.0 - (y as f32 + 0.5) / h as f32 * 2.0,
        1.0 - depth,
        1.0,
    );
    let p = *inv * ndc;
    p.truncate() / p.w
}
