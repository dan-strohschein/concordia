//! The gathers' spatial filter (M9 9.7b), on its own: a synthetic prepass of two surfaces (a floor
//! facing up, a wall facing the camera, meeting along a column) and a noisy gather over them, ten
//! times brighter on the floor. The filter must lower the noise on each surface without pulling
//! either toward the other across the edge.

use concordia_core::math::Vec3;

use super::gather::filter_now;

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
    let out = filter_now(device.as_ref(), &prepass(), (2 * W, 2 * H), &raw, (W, H)).unwrap();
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
