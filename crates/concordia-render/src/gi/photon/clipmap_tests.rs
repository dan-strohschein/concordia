//! The global distance field on the GPU (M9 9.2b) against `concordia-photon`'s CPU union.

use std::num::NonZeroU32;

use concordia_assets::shapes;
use concordia_bvh::Ray;
use concordia_core::math::{IVec3, Mat4, Quat, Vec3};
use concordia_photon::clipmap::{ClipmapSettings, union_distance};
use concordia_sdf::{MeshSdf, SdfSettings};

use super::clipmap_gpu::{ClipInstance, GpuClipmap};
use super::sdf_atlas::SdfAtlas;
use crate::test_gpu;

fn field(mesh: &concordia_assets::MeshData) -> MeshSdf {
    MeshSdf::build(
        &mesh.positions,
        &mesh.indices,
        &SdfSettings {
            resolution: NonZeroU32::new(32).unwrap(),
            ..SdfSettings::default()
        },
    )
    .unwrap()
}

fn settings() -> ClipmapSettings {
    ClipmapSettings {
        levels: 2,
        bricks: NonZeroU32::new(8).unwrap(),
        brick_voxels: NonZeroU32::new(8).unwrap(),
        voxel: 0.125,
    }
}

fn instances_of<'a>(
    fields: &'a [MeshSdf],
    worlds: &[Mat4],
    atlas: &SdfAtlas,
) -> Vec<ClipInstance<'a>> {
    fields
        .iter()
        .zip(worlds)
        .enumerate()
        .map(|(i, (field, world))| ClipInstance {
            field,
            first_record: atlas.first_record(i),
            world: *world,
        })
        .collect()
}

/// A ball and a box, their fields in an atlas, and the clipmap round the origin.
struct Scene {
    device: std::sync::Arc<dyn concordia_rhi::Device>,
    fields: Vec<MeshSdf>,
    atlas: SdfAtlas,
    map: GpuClipmap,
    worlds: Vec<Mat4>,
}

impl Scene {
    fn new() -> Option<Self> {
        let device = test_gpu::device()?;
        let fields = vec![
            field(&shapes::sphere(0.8, 48, 24)),
            field(&shapes::cube([1.0, 0.6, 1.4])),
            // A floor slab: the unit cube stretched 5 × 0.2 × 4 (M9 9.5b).
            field(&shapes::cube([1.0, 1.0, 1.0])),
        ];
        let mut atlas = SdfAtlas::new(device.as_ref(), 16).unwrap();
        atlas
            .set_fields(device.as_ref(), &fields.iter().collect::<Vec<_>>())
            .unwrap();
        let map = GpuClipmap::new(device.as_ref(), &test_gpu::compiler(), settings()).unwrap();
        let worlds = vec![
            Mat4::from_translation(Vec3::new(-1.0, 0.2, 0.3)),
            Mat4::from_scale_rotation_translation(
                Vec3::splat(1.5),
                Quat::from_rotation_y(0.6),
                Vec3::new(1.3, -0.2, -0.4),
            ),
            Mat4::from_scale_rotation_translation(
                Vec3::new(5.0, 0.2, 4.0),
                Quat::IDENTITY,
                Vec3::new(0.0, -1.2, 0.0),
            ),
        ];
        Some(Self {
            device,
            fields,
            atlas,
            map,
            worlds,
        })
    }

    fn instances(&self) -> Vec<ClipInstance<'_>> {
        instances_of(&self.fields, &self.worlds, &self.atlas)
    }

    fn update(&mut self) {
        let instances = instances_of(&self.fields, &self.worlds, &self.atlas);
        let list = self
            .map
            .update(
                self.device.as_ref(),
                self.atlas.refs(),
                &instances,
                usize::MAX,
            )
            .unwrap();
        test_gpu::run(self.device.as_ref(), &list);
    }

    /// Level `k`'s distances at every voxel centre of its current bounds (world voxel order).
    fn level(&self, k: usize) -> Vec<(IVec3, f32)> {
        self.map.read_level(self.device.as_ref(), k).unwrap()
    }

    /// The CPU union at `p`, clamped to level `k`'s truncation.
    fn union(&self, k: usize, p: Vec3) -> f32 {
        let pairs: Vec<(&MeshSdf, Mat4)> = self
            .fields
            .iter()
            .zip(self.worlds.iter().copied())
            .collect();
        let t = self.map.truncation(k);
        union_distance(&pairs, p).clamp(-t, t)
    }

    /// Every voxel of level `k` agrees with the CPU union within one 8-bit step of the widest
    /// (scaled) band plus the sampler's filtering error; beyond the narrowest band both are lower bounds, so there
    /// they need only agree on the sign.
    fn assert_matches_union(&self, k: usize, what: &str) {
        let voxel = self.map.voxel(k);
        let scales = |w: &Mat4| [w.x_axis, w.y_axis, w.z_axis].map(|c| c.truncate().length());
        let narrow = self
            .fields
            .iter()
            .zip(&self.worlds)
            .map(|(f, w)| f.band_width() * scales(w).into_iter().fold(f32::INFINITY, f32::min))
            .fold(f32::INFINITY, f32::min);
        let wide = self
            .fields
            .iter()
            .zip(&self.worlds)
            .map(|(f, w)| f.band_width() * scales(w).into_iter().fold(0.0, f32::max))
            .fold(0.0, f32::max);
        // The fields are sampled no coarser than the clipmap's voxel (`instance_rows`).
        let step = 2.0 * wide / 255.0 * 1.5 + super::sdf_atlas::sampler_error(voxel) + 1e-3;
        let mut checked = 0;
        for (w, gpu) in self.level(k) {
            let p = (w.as_vec3() + Vec3::splat(0.5)) * voxel;
            let cpu = self.union(k, p);
            if (gpu - cpu).abs() <= step {
                checked += 1;
                continue;
            }
            assert!(
                gpu.signum() == cpu.signum() && gpu.abs().min(cpu.abs()) >= narrow - step,
                "{what}: level {k} at {p}: GPU {gpu}, CPU {cpu}"
            );
        }
        assert!(checked > 200, "{what}: {checked} voxels in the band");
    }
}

#[test]
fn global_sdf_matches_union_of_mesh_sdfs() {
    let Some(mut scene) = Scene::new() else {
        return;
    };
    scene.map.follow(Vec3::new(0.3, 0.1, -0.2));
    scene.update();
    for k in 0..2 {
        scene.assert_matches_union(k, "first fill");
    }
}

/// More instances than the composition culls at a time (2,048): those past the first chunk count.
#[test]
fn instances_past_the_first_chunk_are_composed() {
    let Some(mut scene) = Scene::new() else {
        return;
    };
    scene.map.follow(Vec3::new(0.3, 0.1, -0.2));
    let far = Mat4::from_translation(Vec3::new(500.0, 0.0, 0.0));
    let near = instances_of(&scene.fields, &scene.worlds, &scene.atlas);
    let away = ClipInstance {
        world: far,
        ..near[0]
    };
    let instances = [vec![away; 2_100], near].concat();
    let (device, refs) = (scene.device.as_ref(), scene.atlas.refs());
    let list = scene.map.update(device, refs, &instances, usize::MAX);
    test_gpu::run(device, &list.unwrap());
    scene.assert_matches_union(0, "past the first chunk");
}

#[test]
fn moving_one_instance_updates_only_its_bricks() {
    let Some(mut scene) = Scene::new() else {
        return;
    };
    scene.map.follow(Vec3::ZERO);
    scene.update();
    let before = scene.level(0);
    let (old_lo, old_hi) = scene.map.world_bounds(&scene.instances()[0]);
    scene.worlds[0] = Mat4::from_translation(Vec3::new(-1.6, 0.2, 1.0));
    let (new_lo, new_hi) = scene.map.world_bounds(&scene.instances()[0]);
    scene.map.mark_changed(old_lo, old_hi);
    scene.map.mark_changed(new_lo, new_hi);
    let touched = scene.map.dirty_bricks(0);
    scene.update();
    let after = scene.level(0);
    let brick = 8;
    for ((w, a), (_, b)) in before.iter().zip(&after) {
        let in_dirty = touched.contains(&(w.div_euclid(IVec3::splat(brick))).to_array());
        if !in_dirty {
            assert_eq!(
                a.to_bits(),
                b.to_bits(),
                "voxel {w} outside the change kept its bits"
            );
        }
    }
    scene.assert_matches_union(0, "after the move");
}

#[test]
fn clipmap_scrolls_without_full_rebuild() {
    let Some(mut scene) = Scene::new() else {
        return;
    };
    scene.map.follow(Vec3::new(0.5, 0.5, 0.5));
    scene.update();
    scene.map.follow(Vec3::new(1.5, 0.5, 0.5));
    assert_eq!(
        scene.map.dirty_bricks(0).len(),
        64,
        "one slab of level 0 entered"
    );
    scene.update();
    scene.assert_matches_union(0, "after scrolling");
}

#[test]
fn global_sdf_trace_agrees_with_mesh_sdf_trace_near_the_camera() {
    let Some(mut scene) = Scene::new() else {
        return;
    };
    scene.map.follow(Vec3::ZERO);
    scene.update();
    let voxel = scene.map.voxel(0);
    let rays: Vec<Ray> = (0..64)
        .map(|i| {
            let a = i as f32 * 0.37;
            let origin = Vec3::new(-3.4, 1.6 * a.sin(), 3.0 * a.cos());
            let target = Vec3::new(
                -1.0,
                0.2 + 0.4 * (a * 2.0).sin(),
                0.3 + 0.4 * (a * 3.0).cos(),
            );
            Ray {
                origin,
                dir: (target - origin).normalize(),
                t_min: 0.0,
                t_max: 6.0,
            }
        })
        .collect();
    let traced = scene
        .map
        .trace_level(scene.device.as_ref(), 0, &rays)
        .unwrap();
    let mut hits = 0;
    for (ray, gpu) in rays.iter().zip(traced) {
        let cpu = scene
            .fields
            .iter()
            .zip(&scene.worlds)
            .filter_map(|(field, world)| {
                let inv = world.inverse();
                field.trace(&Ray {
                    origin: inv.transform_point3(ray.origin),
                    dir: inv.transform_vector3(ray.dir),
                    ..*ray
                })
            })
            .reduce(f32::min);
        match (cpu, gpu) {
            (Some(c), Some(g)) => {
                assert!(
                    (c - g).abs() <= 1.5 * voxel,
                    "{ray:?}: clipmap {g}, mesh field {c}"
                );
                hits += 1;
            }
            (None, None) => {}
            (c, g) => panic!("{ray:?}: mesh field {c:?}, clipmap {g:?}"),
        }
    }
    assert!(hits > 20, "{hits} rays hit the ball");
}
