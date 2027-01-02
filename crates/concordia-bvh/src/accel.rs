//! Two levels: one BVH per mesh, and one over the instances placing them in the world (a mesh
//! drawn many times is stored once).

use concordia_core::math::{Mat4, Vec3};
use concordia_core::wide;

use crate::BvhError;
use crate::bvh::{Bvh, Tree};
use crate::geometry::Ray;

/// A mesh placed in the world.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Instance {
    /// Which mesh (index into the meshes).
    pub mesh: u32,
    /// Object → world.
    pub world: Mat4,
}

/// Where a ray met an instanced triangle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct InstanceHit {
    /// The instance.
    pub instance: u32,
    /// Distance along the world ray.
    pub t: f32,
    /// Barycentric weight of corner 1.
    pub u: f32,
    /// Barycentric weight of corner 2.
    pub w: f32,
    /// The triangle within the instance's mesh.
    pub prim: u32,
}

/// The two-level acceleration structure.
#[derive(Debug, Clone, Default)]
pub struct Accel {
    meshes: Vec<Bvh>,
    instances: Vec<Instance>,
    /// World → object, per instance.
    inverse: Vec<Mat4>,
    tree: Tree,
}

impl Accel {
    /// Builds the instance level over `instances` of `meshes`.
    /// Instances naming a missing mesh are dropped (`debug_assert`ed: callers validate).
    pub fn build(meshes: Vec<Bvh>, instances: Vec<Instance>) -> Self {
        debug_assert!(instances.iter().all(|i| (i.mesh as usize) < meshes.len()));
        let instances: Vec<Instance> = instances
            .into_iter()
            .filter(|i| (i.mesh as usize) < meshes.len())
            .collect();
        let bounds: Vec<_> = instances
            .iter()
            .map(|i| world_bounds(meshes[i.mesh as usize].bounds(), &i.world))
            .collect();
        Self {
            inverse: instances.iter().map(|i| i.world.inverse()).collect(),
            tree: Tree::build(&bounds),
            meshes,
            instances,
        }
    }

    /// Moves instances (`(index, world)`) and refits the instance level.
    pub fn set_transforms(&mut self, moves: &[(u32, Mat4)]) -> Result<(), BvhError> {
        self.place(moves)?;
        let (meshes, instances) = (&self.meshes, &self.instances);
        let bounds = wide::collect(instances.len(), |i| {
            let instance = &instances[i];
            world_bounds(meshes[instance.mesh as usize].bounds(), &instance.world)
        });
        self.tree.refit(&bounds)
    }

    /// [`Accel::set_transforms`] leaving the instance level as it was.
    fn place(&mut self, moves: &[(u32, Mat4)]) -> Result<(), BvhError> {
        let count = self.instances.len();
        let bad = |k: usize| moves[k].0 as usize >= count || singular(&moves[k].1);
        if !wide::all(moves.len(), |k| !bad(k)) {
            let index = (0..moves.len()).find(|k| bad(*k)).map_or(0, |k| moves[k].0);
            return Err(match index as usize >= count {
                true => BvhError::NoInstance { index, count },
                false => BvhError::Singular { index },
            });
        }
        let inverses = wide::collect(moves.len(), |k| moves[k].1.inverse());
        for (&(index, world), inverse) in moves.iter().zip(inverses) {
            self.instances[index as usize].world = world;
            self.inverse[index as usize] = inverse;
        }
        Ok(())
    }

    /// Makes instance `i` `now(i)`, for each, in one pass; returns how many differed and what
    /// `changed` gives for them (old, new), in order. For hardware's own rays only: the instance
    /// level isn't built over them ([`Accel::instances`] and [`Accel::inverses`] are right;
    /// `intersect`, `occluded` and [`Accel::tree`] need an [`Accel::build`]). After an error
    /// (an instance names a missing mesh) build anew.
    pub fn follow<C: Send>(
        &mut self,
        now: impl Fn(usize) -> Instance + Sync,
        changed: impl Fn(Instance, Instance) -> Option<C> + Sync,
    ) -> Result<(usize, Vec<C>), BvhError> {
        let (count, meshes) = (self.instances.len(), self.meshes.len());
        let (mut instances, mut inverses) = (&mut self.instances[..], &mut self.inverse[..]);
        let mut parts = Vec::new();
        for range in wide::ranges(count) {
            let (mine, rest) = instances.split_at_mut(range.len());
            let (inverse, others) = inverses.split_at_mut(range.len());
            (instances, inverses) = (rest, others);
            parts.push((range.start, mine, inverse, (0, Vec::new(), None)));
        }
        wide::each(&mut parts, count, |(start, held, inverses, out)| {
            for (k, (held, inverse)) in held.iter_mut().zip(inverses.iter_mut()).enumerate() {
                let to = now(*start + k);
                if to == *held {
                    continue;
                }
                if to.mesh as usize >= meshes {
                    out.2 = Some(to.mesh);
                    return;
                }
                out.0 += 1;
                out.1.extend(changed(*held, to));
                (*held, *inverse) = (to, to.world.inverse());
            }
        });
        let (mut differed, mut all) = (0, Vec::new());
        for (.., (moved, changes, missing)) in parts {
            if let Some(index) = missing {
                return Err(BvhError::NoInstance {
                    index,
                    count: meshes,
                });
            }
            differed += moved;
            all.extend(changes);
        }
        Ok((differed, all))
    }

    /// [`Accel::follow`] with any number of instances, in place of all of them; changes nothing
    /// when one names a missing mesh.
    pub fn replace(&mut self, instances: Vec<Instance>) -> Result<(), BvhError> {
        let count = self.meshes.len();
        if let Some(i) = instances.iter().find(|i| i.mesh as usize >= count) {
            return Err(BvhError::NoInstance {
                index: i.mesh,
                count,
            });
        }
        self.inverse = wide::collect(instances.len(), |i| instances[i].world.inverse());
        self.instances = instances;
        Ok(())
    }

    /// The nearest hit along `ray`.
    pub fn intersect(&self, ray: &Ray) -> Option<InstanceHit> {
        let mut nearest = None;
        self.tree.walk(&mut ray.clone(), |i, ray| {
            if let Some(hit) = self.hit_instance(i, ray) {
                ray.t_max = hit.t;
                nearest = Some(hit);
            }
            false
        });
        nearest
    }

    /// True if anything blocks `ray`.
    pub fn occluded(&self, ray: &Ray) -> bool {
        let mut blocked = false;
        self.tree.walk(&mut ray.clone(), |i, ray| {
            let local = self.local(i, ray);
            blocked = self.meshes[self.instances[i as usize].mesh as usize].occluded(&local);
            blocked
        });
        blocked
    }

    /// `ray` in instance `i`'s object space (the same `t` along it: the map is affine).
    fn local(&self, i: u32, ray: &Ray) -> Ray {
        let inv = &self.inverse[i as usize];
        Ray {
            origin: inv.transform_point3(ray.origin),
            dir: inv.transform_vector3(ray.dir),
            ..*ray
        }
    }

    fn hit_instance(&self, i: u32, ray: &Ray) -> Option<InstanceHit> {
        let mesh = &self.meshes[self.instances[i as usize].mesh as usize];
        mesh.intersect(&self.local(i, ray)).map(|h| InstanceHit {
            instance: i,
            t: h.t,
            u: h.u,
            w: h.w,
            prim: h.prim,
        })
    }

    /// The instances.
    pub fn instances(&self) -> &[Instance] {
        &self.instances
    }

    /// The meshes.
    pub fn meshes(&self) -> &[Bvh] {
        &self.meshes
    }

    /// The instance level's tree (over `instances`).
    pub fn tree(&self) -> &Tree {
        &self.tree
    }

    /// World → object, per instance.
    pub fn inverses(&self) -> &[Mat4] {
        &self.inverse
    }
}

/// Whether `world` can't be undone.
fn singular(world: &Mat4) -> bool {
    let det = world.determinant();
    det == 0.0 || !det.is_finite()
}

/// The world bounds of object bounds moved by `world` (all eight corners).
fn world_bounds((lo, hi): (Vec3, Vec3), world: &Mat4) -> (Vec3, Vec3) {
    if lo.cmpgt(hi).any() {
        return (lo, hi);
    }
    (0..8).fold(
        (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY)),
        |(a, b), k| {
            let corner = Vec3::new(
                if k & 1 == 0 { lo.x } else { hi.x },
                if k & 2 == 0 { lo.y } else { hi.y },
                if k & 4 == 0 { lo.z } else { hi.z },
            );
            let p = world.transform_point3(corner);
            (a.min(p), b.max(p))
        },
    )
}
