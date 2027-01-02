//! The probe update on the GPU (M7 7.0d): every probe of any lattice is traced and blended, by both
//! irradiance kernels, and the texture tiles hold the blended light with octahedral borders.

use std::num::NonZeroU64;

use concordia_assets::{AssetRef, Material, shapes};
use concordia_core::math::{Mat4, UVec3, Vec2, Vec3};
use concordia_rhi::{BufferDesc, BufferUsage, Command, Device, MemoryLocation};

use crate::gi::{GiInputs, GiInstance, GiProbes, GiScene, ProbeGrid};
use crate::test_gpu;

/// No side is a multiple of four, so the trace's bricks reach past the lattice.
const COUNTS: UVec3 = UVec3::new(5, 3, 7);
/// Texels across a light tile and a distance tile, borders included.
const TILES: [usize; 2] = [10, 18];

/// A sky brighter to one side and above.
fn sky() -> [Vec3; 9] {
    let mut sh = [Vec3::ZERO; 9];
    sh[0] = Vec3::splat(900.0);
    sh[1] = Vec3::splat(200.0);
    sh[3] = Vec3::splat(300.0);
    sh
}

/// Probes after one update over `scene` under [`sky`], with `rays` rays each.
fn updated(device: &dyn Device, scene: &GiScene, rays: u32) -> GiProbes {
    let mut gi = GiProbes::new(device, &test_gpu::compiler()).unwrap();
    let inputs = GiInputs {
        grid: ProbeGrid {
            origin: Vec3::ZERO,
            counts: COUNTS,
            spacing: 0.5,
        },
        rays,
        sky: Some(sky()),
        ..GiInputs::default()
    };
    gi.update(device, scene, &inputs).unwrap();
    gi
}

#[test]
fn every_probe_is_traced_whatever_the_lattice_and_ray_count() {
    let Some(device) = test_gpu::device() else {
        return;
    };
    let light = |rays| {
        let gi = updated(device.as_ref(), &GiScene::default(), rays);
        let all = gi.irradiances(device.as_ref()).unwrap();
        assert_eq!(all.len() as u32, COUNTS.element_product());
        for (k, probe) in all.iter().enumerate() {
            assert_eq!(
                probe, &all[0],
                "{rays} rays: probe {k} sees the same open sky"
            );
        }
        all.into_iter().next().unwrap()
    };
    // The smaller irradiance kernel, then the one for many rays.
    let (few, many) = (light(256), light(512));
    let spread = |l: &[Vec3]| l.iter().map(|c| c.x).fold(0.0, f32::max);
    assert!(spread(&few) > 1.5 * few.iter().map(|c| c.x).fold(f32::MAX, f32::min));
    for (a, b) in few.iter().zip(&many) {
        assert!((a.x - b.x).abs() < 0.03 * b.x, "{a} against {b}");
    }
}

/// The interior texel that border texel `t` of an `n`-wide tile repeats (octahedral wrap).
fn repeated([x, y]: [usize; 2], n: usize) -> [usize; 2] {
    let last = n - 1;
    let (side, end) = (x == 0 || x == last, y == 0 || y == last);
    let inward = |v: usize| if v == 0 { 1 } else { last - 1 };
    match (side, end) {
        (true, true) => [inward(last - x), inward(last - y)],
        (true, false) => [inward(x), last - y],
        (false, true) => [last - x, inward(y)],
        (false, false) => [x, y],
    }
}

#[test]
fn the_tiles_hold_the_blended_light_and_their_borders_wrap() {
    let Some(device) = test_gpu::device() else {
        return;
    };
    let device = device.as_ref();
    let mesh: AssetRef = "builtin:mesh/floor".parse().unwrap();
    let material: AssetRef = "asset:0193a1c2-7e40-7000-8000-00006d656d6f#material/grey"
        .parse()
        .unwrap();
    let mut scene = GiScene::default();
    scene
        .add_mesh(&mesh, &shapes::cube([50.0, 0.2, 50.0]))
        .unwrap();
    scene.add_material(&material, &Material::default());
    scene.update(&[GiInstance {
        mesh,
        material,
        world: Mat4::from_translation(Vec3::NEG_Y),
    }]);
    let gi = updated(device, &scene, 128);
    let per = TILES.map(|n| n * n);
    let texels = (per[0] + per[1]) as u32 * COUNTS.element_product();
    let out = device
        .create_buffer(&BufferDesc {
            size: NonZeroU64::new(u64::from(texels) * 16).unwrap(),
            usage: BufferUsage::STORAGE | BufferUsage::BINDLESS | BufferUsage::COPY_SRC,
            memory: MemoryLocation::GpuOnly,
            label: "tiles".into(),
        })
        .unwrap();
    let pipeline = test_gpu::compute(device, "gi_check.slang", "gi_tiles_held");
    let push = [gi.params_index(), device.buffer_index(out).unwrap().0];
    test_gpu::run_commands(
        device,
        [
            Command::SetPipeline(pipeline),
            Command::PushConstants(push.iter().flat_map(|w| w.to_le_bytes()).collect()),
            Command::Dispatch {
                groups: [texels.div_ceil(64), 1, 1],
            },
        ],
    );
    let held = test_gpu::download(device, out, u64::from(texels) * 16);
    let held: Vec<Vec2> = held
        .as_chunks::<4>()
        .0
        .iter()
        .map(|t| Vec2::new(f32::from_bits(t[0]), f32::from_bits(t[1])))
        .collect();
    let light = gi.irradiances(device).unwrap();
    for (probe, both) in held.chunks(per[0] + per[1]).enumerate() {
        let (irr, dist) = both.split_at(per[0]);
        for (tile, n) in [(irr, TILES[0]), (dist, TILES[1])] {
            for k in 0..n * n {
                let [x, y] = repeated([k % n, k / n], n);
                assert!(
                    tile[k].max_element() > 0.0,
                    "probe {probe}: texel {k} is empty"
                );
                assert_eq!(tile[k], tile[y * n + x], "probe {probe}: texel {k} of {n}²");
            }
        }
        for (k, blended) in light[probe].iter().enumerate() {
            // The tiles hold an eighth of the light, in 16-bit floats.
            let texel = irr[(k / 8 + 1) * TILES[0] + k % 8 + 1].x * 8.0;
            assert!(
                (texel - blended.x).abs() < 2e-3 * blended.x,
                "{texel} {blended}"
            );
        }
    }
}
