//! The global distance field's clipmap (M9 9.2a): nested levels of bricks round the camera, each
//! with voxels twice the last's (the last is the far field), placed by whole bricks so a move
//! scrolls them (toroidal slots: bricks still inside keep theirs), and the bricks to rebuild: those
//! that entered a level, and those near geometry that moved. The GPU composes the instances' mesh
//! fields into them (9.2b); [`union_distance`] is the CPU reference it is checked against.

use std::collections::BTreeSet;
use std::num::NonZeroU32;

use concordia_core::math::{IVec3, Mat3, Mat4, UVec3, Vec3};
use concordia_sdf::MeshSdf;

use crate::PhotonError;

/// Levels at most.
pub const MAX_LEVELS: u32 = 8;
/// Bricks per level side at most.
pub const MAX_BRICKS: u32 = 64;
/// A changed instance's distances reach this many voxels round it (the field's truncation).
pub const MARGIN_VOXELS: f32 = 4.0;

/// The clipmap's shape.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClipmapSettings {
    /// Levels (1..=[`MAX_LEVELS`]), each with voxels twice the last's.
    pub levels: u32,
    /// Bricks along each side of a level (1..=[`MAX_BRICKS`]).
    pub bricks: NonZeroU32,
    /// Voxels along a brick's side (1..=16).
    pub brick_voxels: NonZeroU32,
    /// Level 0's voxel in metres.
    pub voxel: f32,
}

impl Default for ClipmapSettings {
    fn default() -> Self {
        Self {
            levels: 4,
            bricks: NonZeroU32::new(16).unwrap_or(NonZeroU32::MIN),
            brick_voxels: NonZeroU32::new(8).unwrap_or(NonZeroU32::MIN),
            voxel: 0.125,
        }
    }
}

impl ClipmapSettings {
    fn validate(&self) -> Result<(), PhotonError> {
        let bad = |what, reason: String| Err(PhotonError::invalid(what, reason));
        if !(1..=MAX_LEVELS).contains(&self.levels) {
            return bad("levels", format!("{} is not 1..={MAX_LEVELS}", self.levels));
        }
        if self.bricks.get() > MAX_BRICKS {
            return bad("bricks", format!("{} is over {MAX_BRICKS}", self.bricks));
        }
        if self.brick_voxels.get() > 16 {
            return bad("brick_voxels", format!("{} is over 16", self.brick_voxels));
        }
        if !(self.voxel.is_finite() && self.voxel > 0.0) {
            return bad("voxel", format!("{} is not a positive size", self.voxel));
        }
        Ok(())
    }
}

/// One level's place and the bricks it still has to rebuild.
#[derive(Debug, Clone, Default)]
struct Level {
    /// The world brick at its minimum corner (`None` before the first placement).
    origin: Option<IVec3>,
    /// The brick the camera is in.
    camera: IVec3,
    dirty: BTreeSet<(i32, i32, i32)>,
}

/// The clipmap (see the module).
#[derive(Debug, Clone)]
pub struct Clipmap {
    settings: ClipmapSettings,
    levels: Vec<Level>,
}

impl Clipmap {
    /// A clipmap with `settings`, not yet placed.
    pub fn new(settings: ClipmapSettings) -> Result<Self, PhotonError> {
        settings.validate()?;
        Ok(Self {
            settings,
            levels: vec![Level::default(); settings.levels as usize],
        })
    }

    /// Levels.
    pub fn levels(&self) -> usize {
        self.levels.len()
    }

    /// Level `k`'s voxel in metres.
    pub fn voxel(&self, k: usize) -> f32 {
        self.settings.voxel * (1u32 << k.min(31)) as f32
    }

    /// Level `k`'s brick side in metres.
    pub fn brick_size(&self, k: usize) -> f32 {
        self.voxel(k) * self.settings.brick_voxels.get() as f32
    }

    /// How far round a change level `k` rebuilds, in metres.
    pub fn margin(&self, k: usize) -> f32 {
        self.voxel(k) * MARGIN_VOXELS
    }

    /// The world brick the camera is in at level `k`.
    pub fn camera_brick(&self, k: usize) -> IVec3 {
        self.levels.get(k).map_or(IVec3::ZERO, |l| l.camera)
    }

    /// Level `k`'s bounds (min, max), once placed.
    pub fn level_bounds(&self, k: usize) -> Option<(Vec3, Vec3)> {
        let origin = self.levels.get(k)?.origin?;
        let size = self.brick_size(k);
        let count = self.settings.bricks.get() as i32;
        Some((
            origin.as_vec3() * size,
            (origin + IVec3::splat(count)).as_vec3() * size,
        ))
    }

    /// The world bricks of level `k` (none before it is placed), x fastest.
    pub fn bricks_in(&self, k: usize) -> impl Iterator<Item = IVec3> + '_ {
        let origin = self.levels.get(k).and_then(|l| l.origin);
        let n = self.settings.bricks.get() as i32;
        let count = if origin.is_some() { n * n * n } else { 0 };
        let origin = origin.unwrap_or(IVec3::ZERO);
        (0..count).map(move |i| origin + IVec3::new(i % n, (i / n) % n, i / (n * n)))
    }

    /// The toroidal slot of world brick `brick` (the same rule at every level).
    pub fn slot(&self, brick: IVec3) -> UVec3 {
        brick
            .rem_euclid(IVec3::splat(self.settings.bricks.get() as i32))
            .as_uvec3()
    }

    /// Places every level round `camera`: the first time every brick is dirty, after that only
    /// those that entered (a level that moves by its whole width refills).
    pub fn follow(&mut self, camera: Vec3) {
        if !camera.is_finite() {
            return;
        }
        let n = self.settings.bricks.get() as i32;
        for k in 0..self.levels.len() {
            let size = self.brick_size(k);
            let at = (camera / size).floor().as_ivec3();
            let origin = at - IVec3::splat(n / 2);
            let level = &mut self.levels[k];
            level.camera = at;
            let old = level.origin.replace(origin);
            let inside = |b: IVec3| {
                (b - origin).cmpge(IVec3::ZERO).all() && (b - origin).cmplt(IVec3::splat(n)).all()
            };
            level.dirty.retain(|&(x, y, z)| inside(IVec3::new(x, y, z)));
            for i in 0..n * n * n {
                let b = origin + IVec3::new(i % n, (i / n) % n, i / (n * n));
                let was = old.is_some_and(|o| {
                    (b - o).cmpge(IVec3::ZERO).all() && (b - o).cmplt(IVec3::splat(n)).all()
                });
                if !was {
                    level.dirty.insert((b.x, b.y, b.z));
                }
            }
        }
    }

    /// Marks the bricks near geometry changed within `min..max` (grown by each level's margin).
    pub fn mark_changed(&mut self, min: Vec3, max: Vec3) {
        if !(min.is_finite() && max.is_finite()) {
            return;
        }
        for k in 0..self.levels.len() {
            let (size, margin) = (self.brick_size(k), self.margin(k));
            let (lo, hi) = (min - Vec3::splat(margin), max + Vec3::splat(margin));
            let first = (lo / size).floor().as_ivec3();
            let last = (hi / size).ceil().as_ivec3() - IVec3::ONE;
            let Some((blo, bhi)) = self.level_bounds(k) else {
                continue;
            };
            let first = first.max((blo / size).round().as_ivec3());
            let last = last.min((bhi / size).round().as_ivec3() - IVec3::ONE);
            let level = &mut self.levels[k];
            for z in first.z..=last.z {
                for y in first.y..=last.y {
                    for x in first.x..=last.x {
                        level.dirty.insert((x, y, z));
                    }
                }
            }
        }
    }

    /// Level `k`'s dirty bricks, without taking them (position order).
    pub fn dirty(&self, k: usize) -> Vec<IVec3> {
        self.levels.get(k).map_or_else(Vec::new, |l| {
            l.dirty
                .iter()
                .map(|&(x, y, z)| IVec3::new(x, y, z))
                .collect()
        })
    }

    /// Bricks of level `k` waiting to be rebuilt.
    pub fn dirty_count(&self, k: usize) -> usize {
        self.levels.get(k).map_or(0, |l| l.dirty.len())
    }

    /// Up to `max` of level `k`'s dirty bricks, nearest the camera first (ties by position), no
    /// longer dirty: the rebuilds this frame affords.
    pub fn take_dirty(&mut self, k: usize, max: usize) -> Vec<IVec3> {
        let Some(level) = self.levels.get_mut(k) else {
            return Vec::new();
        };
        let camera = level.camera;
        let mut order: Vec<IVec3> = level
            .dirty
            .iter()
            .map(|&(x, y, z)| IVec3::new(x, y, z))
            .collect();
        order.sort_by_key(|b| ((*b - camera).length_squared(), b.z, b.y, b.x));
        order.truncate(max);
        for b in &order {
            level.dirty.remove(&(b.x, b.y, b.z));
        }
        order
    }
}

/// The mesh's own bounds in its space: the field's, less their padding (the coarsest band).
pub fn mesh_bounds(field: &MeshSdf) -> (Vec3, Vec3) {
    let (lo, hi) = field.bounds();
    let coarsest =
        field.voxel(field.levels().saturating_sub(1)) * field.band_width() / field.voxel(0);
    let pad = Vec3::splat(coarsest);
    (lo + pad, (hi - pad).max(lo + pad))
}

/// The distance at `p` to the nearest of `instances` (fields placed by their world matrices): the
/// CPU reference the GPU's composition is checked against; no instances is infinitely far.
pub fn union_distance(instances: &[(&MeshSdf, Mat4)], p: Vec3) -> f32 {
    instances
        .iter()
        .map(|(field, world)| instance_distance(field, world, p))
        .fold(f32::INFINITY, f32::min)
}

/// The distance at `p` to `field` placed by `world`. Outside the field's bounds: the world
/// distance to the mesh's own bounds (the field's, less their padding of the coarsest band;
/// transformed), which the surface lies within. Inside: the local distance divided by how much the placement stretches the
/// field's gradient there (|Rᵀ n|, R the world → local linear part, n the local gradient; exact
/// near flat faces), kept between the distances the smallest and largest axis scales would give.
/// A stretched slab's edge is then as far as it looks, not the smallest scale's fraction of it.
pub fn instance_distance(field: &MeshSdf, world: &Mat4, p: Vec3) -> f32 {
    let to_local = world.inverse();
    let local = to_local.transform_point3(p);
    let scales: Vec<f32> = [world.x_axis, world.y_axis, world.z_axis]
        .iter()
        .map(|c| c.truncate().length())
        .collect();
    let (least, most) = scales
        .iter()
        .fold((f32::INFINITY, 0.0f32), |(a, b), &s| (a.min(s), b.max(s)));
    let (lo, hi) = field.bounds();
    if local.clamp(lo, hi) != local {
        let (mesh_lo, mesh_hi) = mesh_bounds(field);
        return world
            .transform_vector3(local - local.clamp(mesh_lo, mesh_hi))
            .length();
    }
    let d = field.distance(local);
    let h = field.voxel(0);
    let axis = |v: Vec3| field.distance(local + v * h) - field.distance(local - v * h);
    let n = Vec3::new(axis(Vec3::X), axis(Vec3::Y), axis(Vec3::Z)).normalize_or_zero();
    let stretch = Mat3::from_mat4(to_local).transpose() * n;
    let k = match stretch.length() {
        l if l > 0.0 => (1.0 / l).clamp(least, most),
        _ => least,
    };
    d * k
}
