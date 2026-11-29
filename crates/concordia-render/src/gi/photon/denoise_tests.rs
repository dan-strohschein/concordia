//! The gathers' spatial filter (M9 9.7b), on its own: a synthetic prepass of two surfaces (a floor
//! facing up, a wall facing the camera, meeting along a column) and a noisy gather over them, ten
//! times brighter on the floor. The filter must lower the noise on each surface without pulling
//! either toward the other across the edge.

use concordia_core::math::Vec3;

use super::gather::{GatherKind, ReflectionLobe, filter_now};

const W: u32 = 32;
const H: u32 = 32;
const EDGE: u32 = 16;
const FLOOR: f32 = 10.0;
const WALL: f32 = 1.0;

/// A deterministic value in ±`amp`.
fn noise(i: u32, amp: f32) -> f32 {
    let mut x = i.wrapping_mul(0x9e37_79b9) ^ 0x85eb_ca6b;
    x ^= x >> 15;
    x = x.wrapping_mul(0x2c1b_3c6d);
    x ^= x >> 12;
    ((x & 0xffff) as f32 / 65535.0 * 2.0 - 1.0) * amp
}

/// The prepass (full resolution, twice the gather's size): octahedral normal, roughness, 1 + view
/// distance; the floor left of the edge, the wall right of it.
fn prepass() -> Vec<[f32; 4]> {
    let encode = |n: Vec3| crate::gi::octa::encode(n);
    (0..(2 * W) * (2 * H))
        .map(|i| {
            let x = i % (2 * W);
            let floor = x < 2 * EDGE;
            let n = if floor { Vec3::Y } else { Vec3::Z };
            let e = encode(n);
            [e.x, e.y, 0.5, 1.0 + if floor { 3.0 } else { 3.2 }]
        })
        .collect()
}

/// The noisy gather (half resolution): ±30% noise round each surface's value.
fn gathered() -> Vec<[f32; 4]> {
    (0..W * H)
        .map(|i| {
            let v = if i % W < EDGE { FLOOR } else { WALL };
            let g = v * (1.0 + noise(i, 0.3));
            [g, g, g, 3.0]
        })
        .collect()
}

fn mean_and_variance(values: impl Iterator<Item = f32>) -> (f32, f32) {
    let v: Vec<f32> = values.collect();
    let mean = v.iter().sum::<f32>() / v.len() as f32;
    (
        mean,
        v.iter().map(|x| (x - mean).powi(2)).sum::<f32>() / v.len() as f32,
    )
}

#[test]
fn spatial_filter_lowers_noise_and_keeps_edges() {
    let Some(device) = crate::test_gpu::device() else {
        return;
    };
    let raw = gathered();
    let out = filter_now(
        device.as_ref(),
        (&prepass(), (2 * W, 2 * H)),
        None,
        (&raw, (W, H)),
        (GatherKind::Diffuse, ReflectionLobe::First),
    )
    .unwrap();
    let side = |values: &[[f32; 4]], floor: bool, inset: u32| {
        mean_and_variance((0..W * H).filter_map(|i| {
            let x = i % W;
            let keep = if floor {
                x + inset < EDGE
            } else {
                x >= EDGE + inset
            };
            keep.then_some(values[i as usize][1])
        }))
    };
    for floor in [true, false] {
        let (raw_mean, raw_var) = side(&raw, floor, 3);
        let (mean, var) = side(&out, floor, 3);
        assert!(
            (mean - raw_mean).abs() <= 0.03 * raw_mean,
            "the mean holds ({}): {raw_mean} → {mean}",
            if floor { "floor" } else { "wall" }
        );
        assert!(
            var <= 0.3 * raw_var,
            "noise drops: variance {raw_var} → {var}"
        );
    }
    // Right by the edge each side keeps its own level: the wall isn't lifted toward the floor.
    for y in 2..H - 2 {
        let wall = out[(y * W + EDGE) as usize][1];
        let floor = out[(y * W + EDGE - 1) as usize][1];
        assert!(
            wall <= 1.4 * WALL,
            "row {y}: the wall next to the edge reads {wall}"
        );
        assert!(
            floor >= 0.75 * FLOOR,
            "row {y}: the floor next to the edge reads {floor}"
        );
    }
}

/// The second-lobes prepass target (M9 9.7c): the left `EDGE` columns have a second closure
/// facing up with roughness `roughness`; the rest have none.
fn lobes(roughness: f32) -> Vec<[f32; 4]> {
    let e = crate::gi::octa::encode(Vec3::Y);
    (0..(2 * W) * (2 * H))
        .map(|i| match i % (2 * W) < 2 * EDGE {
            true => [e.x, e.y, 1.0 + roughness, 0.0],
            false => [0.0; 4],
        })
        .collect()
}

#[test]
fn rough_base_lobe_is_still_filtered() {
    let Some(device) = crate::test_gpu::device() else {
        return;
    };
    // One floor whose first closure is a mirror (it alone would not be blurred) and whose second
    // closure, on the left, is rough; the base lobe's gather is noisy there and empty elsewhere.
    let e = crate::gi::octa::encode(Vec3::Y);
    let prepass: Vec<[f32; 4]> = (0..(2 * W) * (2 * H))
        .map(|_| [e.x, e.y, 0.0, 4.0])
        .collect();
    let raw: Vec<[f32; 4]> = (0..W * H)
        .map(|i| match i % W < EDGE {
            true => {
                let g = WALL * (1.0 + noise(i, 0.3));
                [g, g, g, 3.0]
            }
            false => [0.0; 4],
        })
        .collect();
    let out = filter_now(
        device.as_ref(),
        (&prepass, (2 * W, 2 * H)),
        Some(&lobes(0.6)),
        (&raw, (W, H)),
        (GatherKind::Specular, ReflectionLobe::Second),
    )
    .unwrap();
    let left = |values: &[[f32; 4]]| {
        mean_and_variance(
            (0..W * H)
                .filter(|i| i % W + 3 < EDGE)
                .map(|i| values[i as usize][1]),
        )
    };
    let ((raw_mean, raw_var), (mean, var)) = (left(&raw), left(&out));
    assert!(
        (mean - raw_mean).abs() <= 0.03 * raw_mean && var <= 0.3 * raw_var,
        "the rough base lobe is blurred by its own roughness: mean {raw_mean} → {mean}, variance \
         {raw_var} → {var}"
    );
    for y in 2..H - 2 {
        let by_edge = out[(y * W + EDGE - 1) as usize][1];
        assert!(
            by_edge >= 0.85 * WALL,
            "row {y}: pixels without the lobe don't darken it ({by_edge})"
        );
        let beyond = out[(y * W + EDGE) as usize][1];
        assert_eq!(beyond, 0.0, "row {y}: no lobe, no reflection");
    }
}
