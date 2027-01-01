//! The far field's hierarchy (M7 7.0d): rays past the clipmap find the same hits and normals as
//! testing every instance, and trace few of them (M9 9.8b2 traced every instance for every ray).

use std::num::NonZeroU32;

use concordia_assets::shapes;
use concordia_core::math::{Mat4, Quat, Vec3};
use concordia_photon::clipmap::ClipmapSettings;
use concordia_rhi::{Command, CommandList, transfer};
use concordia_sdf::{MeshSdf, SdfSettings};

use super::clipmap_gpu::{ClipInstance, GpuClipmap};
use super::sdf_atlas::SdfAtlas;
use crate::test_gpu;

/// The clipmap's finest voxel: two levels of 8³ bricks of 8 reach 8 m from the eye.
const VOXEL: f32 = 0.125;

/// What one ray found.
struct Found {
    hit: f32,
    /// The hit when every instance is tested.
    all: f32,
    traced: u32,
    /// The cosine between the two ways' normals at the hit.
    agree: f32,
}

/// `count` turned boxes on a grid 30 m and more in front of the origin.
fn placements(count: usize) -> Vec<Mat4> {
    (0..count)
        .map(|i| {
            let at = Vec3::new(
                ((i + 20) % 40) as f32 * 2.5 - 50.0,
                (i * 7 % 5) as f32,
                -30.0 - (i / 40) as f32 * 2.5,
            );
            Mat4::from_rotation_translation(Quat::from_rotation_y(i as f32 * 0.7), at)
        })
        .collect()
}

/// A fan of rays from near the origin over the boxes, some above and behind them.
fn rays() -> Vec<[f32; 8]> {
    (0..256)
        .map(|i| {
            let yaw = ((i % 32) as f32 - 16.0) * 0.06;
            let pitch = ((i / 32) as f32 - 3.0) * 0.03;
            let away = if i % 16 == 15 { 1.0 } else { -1.0 };
            let d = Vec3::new(yaw.sin(), pitch, away * yaw.cos()).normalize();
            [0.0, 2.0, 0.0, 5.0, d.x, d.y, d.z, 1e4]
        })
        .collect()
}

/// What the fan finds among `count` boxes, or `None` without a device.
fn trace(count: usize) -> Option<Vec<Found>> {
    let device = test_gpu::device()?;
    let device = device.as_ref();
    let mesh = shapes::cube([1.0, 1.6, 0.6]);
    let sdf = SdfSettings {
        resolution: NonZeroU32::new(32).unwrap(),
        ..SdfSettings::default()
    };
    let field = MeshSdf::build(&mesh.positions, &mesh.indices, &sdf).unwrap();
    let mut atlas = SdfAtlas::new(device, 16).unwrap();
    atlas.set_fields(device, &[&field]).unwrap();
    let settings = ClipmapSettings {
        levels: 2,
        bricks: NonZeroU32::new(8).unwrap(),
        brick_voxels: NonZeroU32::new(8).unwrap(),
        voxel: VOXEL,
    };
    let mut map = GpuClipmap::new(device, &test_gpu::compiler(), settings).unwrap();
    map.follow(Vec3::ZERO);
    // Two frames, the boxes a little elsewhere in the first: the second fits the first's hierarchy
    // to them.
    for moved in [Vec3::new(0.9, 0.0, -0.7), Vec3::ZERO] {
        let instances: Vec<ClipInstance<'_>> = placements(count)
            .into_iter()
            .map(|world| ClipInstance {
                field: &field,
                first_record: atlas.first_record(0),
                world: Mat4::from_translation(moved) * world,
            })
            .collect();
        let list = map
            .update(device, atlas.refs(), &instances, usize::MAX)
            .unwrap();
        transfer::submit_and_wait(device, &list).unwrap();
    }

    let rays = rays();
    let bytes: Vec<u8> = rays
        .iter()
        .flatten()
        .flat_map(|f| f.to_le_bytes())
        .collect();
    let input = transfer::upload(device, &bytes, "far rays").unwrap();
    let size = rays.len() as u64 * 32;
    let out = transfer::storage_buffer(device, size, "far finds").unwrap();
    let index = |b| device.buffer_index(b).unwrap().0;
    let [rows, held] = map.far_refs();
    assert_eq!(held as usize, count, "every box lies past the clipmap");
    let [fields, tables, texture] = atlas.refs();
    let push = [
        rows,
        held,
        fields,
        tables,
        texture,
        index(input),
        index(out),
        rays.len() as u32,
        (VOXEL * 2.0).to_bits(),
    ];
    let mut list = CommandList::new("far probe");
    list.push(Command::SetPipeline(test_gpu::compute(
        device,
        "far_check.slang",
        "far_probe",
    )));
    list.push(Command::PushConstants(
        push.iter().flat_map(|w| w.to_le_bytes()).collect(),
    ));
    list.push(Command::Dispatch {
        groups: [(rays.len() as u32).div_ceil(64), 1, 1],
    });
    transfer::submit_and_wait(device, &list).unwrap();
    let raw = transfer::download(device, out, size).unwrap();
    device.destroy_buffer(input);
    device.destroy_buffer(out);
    let floats: Vec<f32> = raw
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| f32::from_le_bytes(*b))
        .collect();
    let found = floats.as_chunks::<8>().0.iter().map(|r| Found {
        hit: r[0],
        all: r[1],
        traced: r[2] as u32,
        agree: r[4],
    });
    Some(found.collect())
}

#[test]
fn the_hierarchy_finds_what_testing_every_far_instance_finds() {
    for count in [1, 2, 7, 600] {
        let Some(found) = trace(count) else {
            return;
        };
        let hits = found.iter().filter(|f| f.all >= 0.0).count();
        assert!(hits > 0, "some rays hit one of {count} boxes");
        assert!(hits < found.len(), "and some miss all {count}");
        for (i, f) in found.iter().enumerate() {
            assert_eq!(f.hit, f.all, "ray {i} among {count} boxes");
            assert!(f.agree > 0.999, "ray {i}'s normal: {}", f.agree);
        }
    }
}

#[test]
fn a_ray_traces_few_of_many_far_instances() {
    let Some(found) = trace(2000) else {
        return;
    };
    let mean = found.iter().map(|f| f.traced).sum::<u32>() as f32 / found.len() as f32;
    println!("far instances traced a ray, of 2000: {mean:.1}");
    assert!(
        mean < 20.0,
        "{mean} of 2000 instances sphere traced for each ray"
    );
}
