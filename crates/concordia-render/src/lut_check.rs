//! The shared `lut_sample` shader helper against `LutData::sample`, the CPU trilinear reference,
//! on the GPU (M16 16.3a): a LUT uploaded by `Uploads::lut` as a 3D RGBA16F texture.

use concordia_assets::{LutData, parse_cube};
use concordia_rhi::{BufferDesc, BufferUsage, Command, Device, MemoryLocation};

use crate::gpu::Uploads;
use crate::test_gpu;

/// Our own warm grade (`tools/fixtures/make_lut.py`).
const WARM: &str = include_str!("../../../tests/fixtures/lut/warm_17.cube");

/// A non-linear size-5 table over a domain that isn't 0..1 on any channel.
fn wide_domain() -> LutData {
    let (min, max) = ([-1.0, 0.5, 0.0], [3.0, 2.5, 8.0]);
    let mut rows = Vec::new();
    for b in 0..5 {
        for g in 0..5 {
            for r in 0..5 {
                let [r, g, b] = [r, g, b].map(|i| i as f32 / 4.0);
                rows.push([(r * 3.0).sin(), g * g + 0.25 * b, 1.0 - r * b]);
            }
        }
    }
    LutData::new(5, min, max, &rows).unwrap()
}

/// Points spread over the domain, plus a quarter of it beyond each side (clamped), and NaNs.
fn points(lut: &LutData) -> Vec<[f32; 3]> {
    let (lo, hi) = (lut.domain_min(), lut.domain_max());
    (0..1024u32)
        .map(|i| {
            let h = i.wrapping_mul(2_654_435_761);
            let t = [h & 0x3ff, (h >> 10) & 0x3ff, (h >> 20) & 0x3ff].map(|v| v as f32 / 1023.0);
            [0, 1, 2].map(|c| lo[c] + (hi[c] - lo[c]) * (t[c] * 1.5 - 0.25))
        })
        .chain(nan_points(lo, hi))
        .collect()
}

/// A NaN on each channel in turn (it reads as the domain's minimum), the rest mid-domain.
fn nan_points(lo: [f32; 3], hi: [f32; 3]) -> impl Iterator<Item = [f32; 3]> {
    (0..3).map(move |c| {
        let mut p = [0, 1, 2].map(|k| (lo[k] + hi[k]) * 0.5);
        p[c] = f32::NAN;
        p
    })
}

/// The largest change between neighbouring texels on any channel.
fn largest_step(lut: &LutData) -> f32 {
    let n = lut.size();
    let mut step = 0.0f32;
    for z in 0..n {
        for y in 0..n {
            for x in 0..n {
                let here = lut.texel(x, y, z);
                for [dx, dy, dz] in [[1, 0, 0], [0, 1, 0], [0, 0, 1]] {
                    if x + dx < n && y + dy < n && z + dz < n {
                        let next = lut.texel(x + dx, y + dy, z + dz);
                        (0..3).for_each(|c| step = step.max((next[c] - here[c]).abs()));
                    }
                }
            }
        }
    }
    step
}

/// `lut` sampled on the GPU at `points`.
fn gpu_samples(device: &dyn Device, lut: &LutData, points: &[[f32; 3]]) -> Vec<[f32; 3]> {
    let mut up = Uploads::new();
    let texture = up.lut(device, lut, "lut check").unwrap();
    up.flush(device).unwrap();
    let bytes: Vec<u8> = points
        .iter()
        .flat_map(|p| [p[0], p[1], p[2], 0.0])
        .flat_map(f32::to_le_bytes)
        .collect();
    let input = concordia_rhi::transfer::upload(device, &bytes, "lut points").unwrap();
    let size = bytes.len() as u64;
    let out = device
        .create_buffer(&BufferDesc {
            size: std::num::NonZeroU64::new(size).unwrap(),
            usage: BufferUsage::STORAGE | BufferUsage::BINDLESS | BufferUsage::COPY_SRC,
            memory: MemoryLocation::GpuOnly,
            label: "lut out".into(),
        })
        .unwrap();
    let index = |b| device.buffer_index(b).unwrap().0;
    let words = [
        device.texture_index(texture).unwrap().0,
        lut.size(),
        index(input),
        index(out),
        points.len() as u32,
    ];
    let (lo, hi) = (lut.domain_min(), lut.domain_max());
    let push: Vec<u8> = words
        .iter()
        .flat_map(|w| w.to_le_bytes())
        .chain(lo.iter().chain(&hi).flat_map(|f| f.to_le_bytes()))
        .collect();
    let pipeline = test_gpu::compute(device, "lut_check.slang", "lut_check");
    test_gpu::run_commands(
        device,
        [
            Command::SetPipeline(pipeline),
            Command::PushConstants(push),
            Command::Dispatch {
                groups: [(points.len() as u32).div_ceil(64), 1, 1],
            },
        ],
    );
    let got = test_gpu::download(device, out, size);
    device.destroy_texture(texture);
    got.as_chunks::<4>()
        .0
        .iter()
        .map(|w| [w[0], w[1], w[2]].map(f32::from_bits))
        .collect()
}

#[test]
fn lut_gpu_sample_matches_cpu_reference() {
    let Some(device) = test_gpu::device() else {
        return;
    };
    let luts = [
        ("warm 17", parse_cube(WARM).unwrap()),
        ("identity", LutData::identity(33).unwrap()),
        ("wide domain", wide_domain()),
    ];
    for (name, lut) in luts {
        // Filtering hardware weights with 8-bit fractions: up to 1/256 of a step per axis.
        let tolerance = 3.0 * largest_step(&lut) / 256.0 + 1e-4;
        let points = points(&lut);
        let gpu = gpu_samples(device.as_ref(), &lut, &points);
        let wrong: Vec<_> = points
            .iter()
            .zip(&gpu)
            .map(|(p, g)| (*p, *g, lut.sample(*p)))
            .filter(|(_, g, c)| {
                (0..3).any(|k| {
                    let off = (g[k] - c[k]).abs();
                    off.is_nan() || off > tolerance
                })
            })
            .collect();
        assert!(
            wrong.is_empty(),
            "{name}: {} of {} beyond {tolerance}, e.g. (point, gpu, cpu) {:?}",
            wrong.len(),
            points.len(),
            &wrong[..wrong.len().min(3)]
        );
    }
}
