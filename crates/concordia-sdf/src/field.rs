//! A mesh's signed distance field: levels of sparse bricks over the mesh's bounds, distances kept
//! only in a narrow band round the surface (further out, only the sign), built deterministically
//! (ADR-0201). Distances are exact to the nearest triangle (`Bvh::closest`); signs come from
//! generalized winding numbers, and on an open mesh (reported: `MeshSdf::open`) also from the side
//! of the nearest surface: a valley's air is outside though the sheet surrounds most of it.

use concordia_bvh::{Bvh, Ray};
use concordia_core::math::{UVec3, Vec3};
use rayon::prelude::*;

use crate::sides::Sides;
use crate::winding::Winding;
use crate::{SdfError, SdfSettings, mesh};

/// Cells along a brick's side; a brick holds `BRICK + 1` samples per side, sharing its border
/// samples with its neighbours.
pub const BRICK: u32 = 7;
/// Samples per brick (8³).
pub const BRICK_SAMPLES: usize = ((BRICK + 1) * (BRICK + 1) * (BRICK + 1)) as usize;
/// A table entry for a brick wholly outside the band, outside the mesh.
pub const EMPTY_OUTSIDE: u32 = u32::MAX;
/// A table entry for a brick wholly outside the band, inside the mesh.
pub const EMPTY_INSIDE: u32 = u32::MAX - 1;
/// A ray hits when it comes within this many voxels of the surface: walls thinner than a voxel
/// still stop rays (the minimum thickness; Wright 2015).
const HIT_VOXELS: f32 = 0.5;
/// Sphere-tracing steps at most.
const MAX_STEPS: u32 = 512;

/// One level of a field.
#[derive(Debug, Clone, PartialEq)]
pub struct SdfLevel {
    /// Voxel size in metres.
    pub voxel: f32,
    /// Bricks along x, y and z.
    pub bricks: UVec3,
    /// Per brick (x fastest): its index in `data`, or [`EMPTY_OUTSIDE`] / [`EMPTY_INSIDE`].
    pub table: Vec<u32>,
    /// Stored bricks' samples, [`BRICK_SAMPLES`] each (x fastest), in metres.
    pub data: Vec<f32>,
}

/// A mesh's distance field (see the module).
#[derive(Debug, Clone, PartialEq)]
pub struct MeshSdf {
    pub(crate) origin: Vec3,
    pub(crate) extent: Vec3,
    pub(crate) band: u32,
    pub(crate) open: bool,
    pub(crate) levels: Vec<SdfLevel>,
}

impl MeshSdf {
    /// Builds the field of the triangles `indices` makes of `positions` with `settings`.
    pub fn build(
        positions: &[[f32; 3]],
        indices: &[u32],
        settings: &SdfSettings,
    ) -> Result<Self, SdfError> {
        settings.validate()?;
        let triangles = mesh::triangles(positions, indices)?;
        let bvh = Bvh::build(&triangles);
        let (lo, hi) = bvh.bounds();
        let size = (hi - lo).max_element();
        if size.is_nan() || size <= 0.0 {
            return Err(SdfError::invalid("mesh", "its bounds have no size"));
        }
        let voxel = size / settings.resolution.get() as f32;
        // Room for the coarsest level's band round the mesh.
        let coarsest = voxel * (1u32 << (settings.mips - 1)) as f32;
        let margin = coarsest * (settings.band + 1) as f32;
        let (origin, extent) = (
            lo - Vec3::splat(margin),
            hi - lo + Vec3::splat(2.0 * margin),
        );
        let winding = Winding::new(&bvh);
        let open = mesh::is_open(&triangles);
        let sides = open.then(|| Sides::new(&triangles));
        let levels = (0..settings.mips)
            .map(|k| {
                let job = LevelJob {
                    bvh: &bvh,
                    winding: &winding,
                    sides: sides.as_ref(),
                    origin,
                    voxel: voxel * (1u32 << k) as f32,
                    band: settings.band,
                };
                job.build(extent)
            })
            .collect();
        Ok(Self {
            origin,
            extent,
            band: settings.band,
            open,
            levels,
        })
    }

    /// Whether the mesh had an edge not shared by exactly two triangles (its sign is the winding
    /// number's best answer, not a closed surface's).
    pub fn open(&self) -> bool {
        self.open
    }

    /// The field's bounds (min, max): the mesh's, grown by the coarsest band.
    pub fn bounds(&self) -> (Vec3, Vec3) {
        (self.origin, self.origin + self.extent)
    }

    /// Levels (each with voxels twice the last's).
    pub fn levels(&self) -> usize {
        self.levels.len()
    }

    /// Level `k` (`None` past the last).
    pub fn level(&self, k: usize) -> Option<&SdfLevel> {
        self.levels.get(k)
    }

    /// Level `k`'s voxel size (the last level's past the end).
    pub fn voxel(&self, k: usize) -> f32 {
        self.levels
            .get(k.min(self.levels.len().saturating_sub(1)))
            .map_or(0.0, |l| l.voxel)
    }

    /// Level 0's band: distances out to it are kept.
    pub fn band_width(&self) -> f32 {
        self.voxel(0) * self.band as f32
    }

    /// The signed distance at `p` from level 0 (see [`MeshSdf::distance_at`]).
    pub fn distance(&self, p: Vec3) -> f32 {
        self.distance_at(0, p)
    }

    /// The signed distance at `p` from level `k`: trilinear inside the band, the band's width
    /// (signed) beyond it, and outside the field at least the distance to its bounds.
    pub fn distance_at(&self, k: usize, p: Vec3) -> f32 {
        let Some(level) = self.levels.get(k.min(self.levels.len().saturating_sub(1))) else {
            return f32::INFINITY;
        };
        let (lo, hi) = self.bounds();
        let outside = (lo - p).max(p - hi).max(Vec3::ZERO).length();
        if outside > 0.0 {
            return outside + level.voxel * self.band as f32;
        }
        level.sample(self.origin, self.band, p)
    }

    /// The first hit of `ray` (sphere tracing, Hart 1996, on level 0): where it comes within half
    /// a voxel of the surface, or `None`.
    pub fn trace(&self, ray: &Ray) -> Option<f32> {
        let len = ray.dir.length();
        if len.is_nan() || len <= 0.0 || !ray.origin.is_finite() {
            return None;
        }
        let dir = ray.dir / len;
        let eps = HIT_VOXELS * self.voxel(0);
        let mut t = ray.t_min * len;
        let t_max = ray.t_max * len;
        for _ in 0..MAX_STEPS {
            if t > t_max {
                return None;
            }
            let d = self.distance(ray.origin + dir * t);
            if d < eps {
                return Some(t / len);
            }
            t += d.max(eps * 0.5);
        }
        None
    }
}

impl SdfLevel {
    /// Samples along each axis.
    fn samples(&self) -> UVec3 {
        self.bricks * BRICK + UVec3::ONE
    }

    /// The trilinear distance at `p` (inside the field's bounds).
    fn sample(&self, origin: Vec3, band: u32, p: Vec3) -> f32 {
        let far = self.voxel * band as f32;
        let cells = (self.samples() - UVec3::ONE).as_vec3();
        let g = ((p - origin) / self.voxel).clamp(Vec3::ZERO, cells);
        let cell = g.floor().min(cells - Vec3::ONE).max(Vec3::ZERO).as_uvec3();
        let f = g - cell.as_vec3();
        let brick = (cell / BRICK).min(self.bricks - UVec3::ONE);
        let local = cell - brick * BRICK;
        let entry = self.table[index(brick, self.bricks)];
        let corner = |dx: u32, dy: u32, dz: u32| match entry {
            EMPTY_OUTSIDE => far,
            EMPTY_INSIDE => -far,
            b => {
                let at = local + UVec3::new(dx, dy, dz);
                self.data[b as usize * BRICK_SAMPLES + index(at, UVec3::splat(BRICK + 1))]
            }
        };
        let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t;
        let x00 = lerp(corner(0, 0, 0), corner(1, 0, 0), f.x);
        let x10 = lerp(corner(0, 1, 0), corner(1, 1, 0), f.x);
        let x01 = lerp(corner(0, 0, 1), corner(1, 0, 1), f.x);
        let x11 = lerp(corner(0, 1, 1), corner(1, 1, 1), f.x);
        lerp(lerp(x00, x10, f.y), lerp(x01, x11, f.y), f.z)
    }
}

/// The flat index of `at` in a grid of `size` (x fastest).
fn index(at: UVec3, size: UVec3) -> usize {
    (at.x + size.x * (at.y + size.y * at.z)) as usize
}

/// What building one level needs.
struct LevelJob<'a> {
    bvh: &'a Bvh,
    winding: &'a Winding<'a>,
    /// An open mesh's sides.
    sides: Option<&'a Sides<'a>>,
    origin: Vec3,
    voxel: f32,
    band: u32,
}

impl LevelJob<'_> {
    fn build(&self, extent: Vec3) -> SdfLevel {
        let cells = (extent / self.voxel).ceil().as_uvec3().max(UVec3::ONE);
        let bricks = (cells + UVec3::splat(BRICK - 1)) / BRICK;
        let count = (bricks.x * bricks.y * bricks.z) as usize;
        // Each brick on its own (in parallel, collected in order: the build is deterministic).
        let built: Vec<Option<Vec<f32>>> = (0..count)
            .into_par_iter()
            .map(|i| self.brick(unindex(i, bricks)))
            .collect();
        let mut table = Vec::with_capacity(count);
        let mut data = Vec::new();
        for (i, brick) in built.into_iter().enumerate() {
            match brick {
                Some(samples) => {
                    table.push((data.len() / BRICK_SAMPLES) as u32);
                    data.extend(samples);
                }
                None => table.push(self.empty(unindex(i, bricks))),
            }
        }
        SdfLevel {
            voxel: self.voxel,
            bricks,
            table,
            data,
        }
    }

    /// Brick `b`'s samples, or `None` when the whole brick is beyond the band.
    fn brick(&self, b: UVec3) -> Option<Vec<f32>> {
        let far = self.voxel * self.band as f32;
        let center = self.origin
            + (b * BRICK).as_vec3() * self.voxel
            + Vec3::splat(BRICK as f32 * 0.5 * self.voxel);
        let reach = BRICK as f32 * 0.5 * self.voxel * 3f32.sqrt() + far;
        self.bvh.closest(center, reach)?;
        let side = BRICK + 1;
        let samples: Vec<f32> = (0..BRICK_SAMPLES)
            .map(|s| {
                let local = unindex(s, UVec3::splat(side));
                let p = self.origin + (b * BRICK + local).as_vec3() * self.voxel;
                let d = self
                    .bvh
                    .closest(p, far)
                    .map_or(far, |c| c.distance)
                    .min(far);
                match self.inside(p) {
                    true => -d,
                    false => d,
                }
            })
            .collect();
        let edge = samples.iter().all(|d| d.abs() >= far);
        (!edge).then_some(samples)
    }

    /// The table entry of empty brick `b`: inside or outside by its centre's winding number.
    fn empty(&self, b: UVec3) -> u32 {
        let center = self.origin
            + (b * BRICK).as_vec3() * self.voxel
            + Vec3::splat(BRICK as f32 * 0.5 * self.voxel);
        match self.inside(center) {
            true => EMPTY_INSIDE,
            false => EMPTY_OUTSIDE,
        }
    }

    /// Whether `p` is inside: on a closed mesh, |winding number| over a half (either orientation);
    /// on an open one, behind its nearest surface or wound round by it.
    fn inside(&self, p: Vec3) -> bool {
        let winding = self.winding.at(p);
        let Some(sides) = self.sides else {
            return winding.abs() > 0.5;
        };
        let nearest = || self.bvh.closest(p, f32::INFINITY);
        winding > 0.5 || nearest().is_some_and(|at| sides.behind(p, &at))
    }
}

/// The grid position of flat index `i` in a grid of `size` (x fastest).
fn unindex(i: usize, size: UVec3) -> UVec3 {
    let i = i as u32;
    UVec3::new(i % size.x, (i / size.x) % size.y, i / (size.x * size.y))
}
