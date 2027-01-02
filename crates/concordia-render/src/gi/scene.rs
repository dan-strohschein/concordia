//! What GI's rays see: simplified proxy meshes, one look per material, and the instances placed
//! this frame (refitted when only transforms change).

use crate::kinds::Kinds;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};

use concordia_assets::{AssetRef, Material, MaterialNode, MeshData};
use concordia_bvh::{Accel, Bvh, Instance, Triangle};
use concordia_core::math::{Mat4, Vec3};
use concordia_core::quick_hash::QuickMap;

use super::GiError;
use super::moved::Bounds;

/// What a GI ray sees of a material: diffuse albedo and emission (nits).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GiLook {
    /// Diffuse albedo (linear).
    pub albedo: Vec3,
    /// Emitted luminance in nits.
    pub emission: Vec3,
}

/// A mesh placed with a material this frame.
#[derive(Debug, Clone, PartialEq)]
pub struct GiInstance {
    /// The mesh.
    pub mesh: AssetRef,
    /// Its material.
    pub material: AssetRef,
    /// Object → world.
    pub world: Mat4,
}

/// What [`GiScene::update`] did.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct UpdateReport {
    /// The instance level was rebuilt (else refitted).
    pub rebuilt: bool,
    /// Instances whose transform changed.
    pub moved: usize,
    /// Instances left out (their mesh has no proxy).
    pub skipped: usize,
    /// World bounds (min, max) of what changed: a moved instance's old and new place, and every
    /// instance that appeared or went (M9 9.0b5; probes there relocate).
    pub changed: Vec<(Vec3, Vec3)>,
}

/// GI's scene, kept across frames.
#[derive(Debug, Default)]
pub struct GiScene {
    meshes: BTreeMap<AssetRef, u32>,
    proxies: Vec<Bvh>,
    /// Bumped whenever a proxy is added or replaced (hardware structures rebuild).
    mesh_version: u64,
    materials: BTreeMap<AssetRef, u32>,
    looks: Vec<GiLook>,
    /// The look of a material GI doesn't know (a mid grey), once needed.
    fallback: Option<u32>,
    accel: Accel,
    /// The proxies are others than the instance level's: it must be built anew.
    stale: bool,
    instance_materials: Vec<u32>,
    /// Changes with anything in it; no two scenes' are equal (0: never changed).
    revision: u64,
}

/// Proxies keep at least this many triangles (smaller meshes are used whole).
const MIN_TRIANGLES: usize = 32;
/// Proxies stay within this fraction of their mesh's extent.
const PROXY_ERROR: f32 = 0.01;
/// And within this many metres: rays start about a voxel (0.125 m) off the drawn surface, and must
/// not start under its proxy.
const PROXY_METRES: f32 = 0.05;
/// What GI sees of a material it doesn't know.
pub(crate) const FALLBACK: GiLook = GiLook {
    albedo: Vec3::splat(0.5),
    emission: Vec3::ZERO,
};

/// `mesh` simplified for GI rays (within 1% of its extent and 5 cm, at least 32 triangles).
pub fn proxy(mesh: &MeshData) -> Result<Vec<Triangle>, GiError> {
    let fail = |reason: String| GiError::Proxy {
        mesh: format!("{} triangles", mesh.indices.len() / 3),
        reason,
    };
    let indices = if mesh.indices.len() / 3 <= MIN_TRIANGLES {
        check(mesh).map_err(fail)?;
        mesh.indices.clone()
    } else {
        let (lo, hi) = mesh.aabb;
        let extent = (Vec3::from(hi) - Vec3::from(lo)).max_element();
        meshopt_sys::safe::simplify(
            &mesh.indices,
            &mesh.positions,
            MIN_TRIANGLES * 3,
            PROXY_ERROR.min(PROXY_METRES / extent.max(f32::MIN_POSITIVE)),
        )
        .map_err(|e| fail(e.to_string()))?
        .indices
    };
    Ok(indices
        .as_chunks::<3>()
        .0
        .iter()
        .map(|c| Triangle {
            v: [0, 1, 2].map(|k| Vec3::from(mesh.positions[c[k] as usize])),
        })
        .collect())
}

fn instance((mesh, world): (u32, Mat4)) -> Instance {
    Instance { mesh, world }
}

/// `instance`'s world bounds, if they reach one of `regions` (`None`: anywhere); `None` too for an
/// unknown mesh.
fn reaching(proxies: &[Bvh], instance: &Instance, regions: Option<&[Bounds]>) -> Option<Bounds> {
    let world = &instance.world;
    let (lo, hi) = proxies.get(instance.mesh as usize)?.bounds();
    let meets = |(lo, hi): &Bounds| {
        let meets = |(a, b): &Bounds| lo.cmple(*b).all() && hi.cmpge(*a).all();
        regions.is_none_or(|r| r.iter().any(meets))
    };
    // Most of a crowd is far off: a sphere round the box tells, cheaper than its corners.
    let axes = [world.x_axis, world.y_axis, world.z_axis].map(|a| a.truncate().length_squared());
    let radius = lo.abs().max(hi.abs()).length() * axes.iter().sum::<f32>().sqrt() * 1.001;
    let at = world.w_axis.truncate();
    if radius.is_finite() && !meets(&(at - radius, at + radius)) {
        return None;
    }
    let corners = (0..8).map(|i| {
        let pick = |bit: u32, a: f32, b: f32| if i & bit == 0 { a } else { b };
        world.transform_point3(Vec3::new(
            pick(1, lo.x, hi.x),
            pick(2, lo.y, hi.y),
            pick(4, lo.z, hi.z),
        ))
    });
    let bounds = corners.fold(
        (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY)),
        |(a, b), c| (a.min(c), b.max(c)),
    );
    meets(&bounds).then_some(bounds)
}

/// The bounds of the instances in `now` or `before` but not both (by mesh and exact transform,
/// counting repeats): one that only changed its place in the list didn't change.
fn unpaired(now: &[(Instance, Bounds)], before: &[(Instance, Bounds)]) -> Vec<Bounds> {
    let key = |i: &Instance| (i.mesh, i.world.to_cols_array().map(f32::to_bits));
    let mut count: QuickMap<(u32, [u32; 16]), i64> = QuickMap::default();
    for (i, _) in now {
        *count.entry(key(i)).or_default() += 1;
    }
    for (i, _) in before {
        *count.entry(key(i)).or_default() -= 1;
    }
    let mut changed = Vec::new();
    for (side, list) in [(1, now), (-1, before)] {
        for (i, bounds) in list {
            let left = count.get_mut(&key(i));
            if let Some(n) = left.filter(|n| **n * side > 0) {
                *n -= side;
                changed.push(*bounds);
            }
        }
    }
    changed
}

/// A whole index list is triangles over existing vertices.
fn check(mesh: &MeshData) -> Result<(), String> {
    if !mesh.indices.len().is_multiple_of(3) {
        return Err(format!("{} indices", mesh.indices.len()));
    }
    match mesh
        .indices
        .iter()
        .find(|&&i| i as usize >= mesh.positions.len())
    {
        Some(i) => Err(format!("index {i} of {} vertices", mesh.positions.len())),
        None => Ok(()),
    }
}

/// What a GI ray sees of `material`.
pub fn material(material: &Material) -> GiLook {
    let slabs: Vec<_> = material
        .nodes
        .values()
        .filter_map(|n| match n {
            MaterialNode::Slab(s) => Some(s),
            _ => None,
        })
        .collect();
    if slabs.is_empty() {
        return GiLook {
            albedo: Vec3::ZERO,
            emission: Vec3::ZERO,
        };
    }
    let n = slabs.len() as f32;
    let albedo = slabs.iter().fold(Vec3::ZERO, |a, s| {
        let [r, g, b, _] = s.base_color;
        a + Vec3::new(r, g, b) * (1.0 - s.metallic.clamp(0.0, 1.0))
    });
    let emission = slabs.iter().fold(Vec3::ZERO, |a, s| {
        a + Vec3::from(s.emissive) * s.emissive_strength.max(0.0)
    });
    GiLook {
        albedo: albedo / n,
        emission: emission / n,
    }
}

/// What walks the scene's rays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Walk {
    /// Our own tree over the instances (on the CPU or in shaders).
    Software,
    /// Hardware's: ours isn't kept up with instances that move.
    Hardware,
}

impl Walk {
    /// What walks them on `device`.
    pub(crate) fn on(device: &dyn concordia_rhi::Device) -> Self {
        match device.caps().ray_tracing {
            true => Self::Hardware,
            false => Self::Software,
        }
    }
}

impl GiScene {
    /// The draws of `world` it places, by instance.
    pub(crate) fn placed_draws(&self, world: &crate::RenderWorld, kinds: &Kinds) -> Vec<u32> {
        let known = kinds.each(|k| self.has_mesh(&k.mesh));
        concordia_core::wide::filter_map(world.draws.len(), |i| known[i].then_some(i as u32))
    }

    /// Changes whenever what the GPU holds of it would.
    pub(crate) fn revision(&self) -> u64 {
        self.revision
    }

    /// Takes a new revision.
    fn revise(&mut self) {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        self.revision = NEXT.fetch_add(1, Ordering::Relaxed);
    }

    /// Adds (or replaces) `reference`'s proxy.
    pub fn add_mesh(&mut self, reference: &AssetRef, mesh: &MeshData) -> Result<(), GiError> {
        let bvh = Bvh::build(&proxy(mesh)?);
        match self.meshes.get(reference) {
            Some(&i) => self.proxies[i as usize] = bvh,
            None => {
                self.meshes
                    .insert(reference.clone(), self.proxies.len() as u32);
                self.proxies.push(bvh);
            }
        }
        // The instance level holds copies of the proxies: rebuild it next update.
        self.stale = true;
        self.mesh_version += 1;
        self.revise();
        Ok(())
    }

    /// Drops `reference`'s proxy (a released mesh); false when it had none.
    pub fn remove_mesh(&mut self, reference: &AssetRef) -> bool {
        let Some(i) = self.meshes.remove(reference) else {
            return false;
        };
        let last = self.proxies.len() as u32 - 1;
        self.proxies.swap_remove(i as usize);
        if i != last
            && let Some(moved) = self.meshes.values_mut().find(|v| **v == last)
        {
            *moved = i;
        }
        self.stale = true;
        self.mesh_version += 1;
        self.revise();
        true
    }

    /// Adds (or replaces) `reference`'s look.
    pub fn add_material(&mut self, reference: &AssetRef, look: &Material) {
        let look = material(look);
        self.revise();
        match self.materials.get(reference) {
            Some(&i) => self.looks[i as usize] = look,
            None => {
                self.materials
                    .insert(reference.clone(), self.looks.len() as u32);
                self.looks.push(look);
            }
        }
    }

    /// Places this frame's instances: a refit when the same meshes keep their order, else a
    /// rebuild.
    pub fn update(&mut self, instances: &[GiInstance]) -> UpdateReport {
        let known = instances.iter().filter_map(|i| {
            let (mesh, look) = self.known(&i.mesh, &i.material)?;
            Some(((mesh, i.world), look))
        });
        let (placed, looks): (Vec<_>, Vec<_>) = known.unzip();
        let skipped = instances.len() - placed.len();
        let now = |i: usize| instance(placed[i]);
        let report = self.put((placed.len(), now), looks, Walk::Software, None);
        UpdateReport { skipped, ..report }
    }

    /// [`GiScene::update`] with `world`'s draws, for rays that `walk` it so; only changes that
    /// reach one of `regions` are reported.
    pub(crate) fn place(
        &mut self,
        world: &crate::RenderWorld,
        kinds: &Kinds,
        walk: Walk,
        regions: &[Bounds],
    ) -> UpdateReport {
        let draws = &world.draws;
        let known = kinds.each(|k| self.known(&k.mesh, &k.material));
        let all = known.answers().iter().all(Option::is_some);
        // Without proxies for all, only those with one are placed.
        let some = match all {
            true => Vec::new(),
            false => concordia_core::wide::filter_map(draws.len(), |i| known[i].map(|_| i)),
        };
        let count = if all { draws.len() } else { some.len() };
        let of = |k: usize| {
            let i = if all { k } else { some[k] };
            (known[i].unwrap_or_default(), draws[i].world)
        };
        let looks = concordia_core::wide::collect(count, |k| of(k).0.1);
        let now = |k: usize| {
            let ((mesh, _), world) = of(k);
            instance((mesh, world))
        };
        let report = self.put((count, now), looks, walk, Some(regions));
        UpdateReport {
            skipped: draws.len() - count,
            ..report
        }
    }

    /// The proxy of `mesh` and the look of `material`; `None` for a mesh without a proxy.
    fn known(&mut self, mesh: &AssetRef, material: &AssetRef) -> Option<(u32, u32)> {
        let proxy = *self.meshes.get(mesh)?;
        Some((proxy, self.look_of(material)))
    }

    /// Places `count` instances of proxies, `now(i)` each, with the looks `materials`.
    fn put(
        &mut self,
        (count, now): (usize, impl Fn(usize) -> Instance + Sync + Send),
        materials: Vec<u32>,
        walk: Walk,
        regions: Option<&[Bounds]>,
    ) -> UpdateReport {
        let counted = !self.stale && count == self.accel.instances().len();
        let (proxies, accel) = (&self.proxies, &mut self.accel);
        let reached = |i: &Instance| Some((*i, reaching(proxies, i, regions)?));
        let (rebuilt, moved, changed) = if counted && walk == Walk::Hardware {
            let both = |was: Instance, is: Instance| {
                let both = (reached(&was), reached(&is));
                (both.0.is_some() || both.1.is_some()).then_some(both)
            };
            match accel.follow(&now, both) {
                Ok((moved, both)) => {
                    let (before, now): (Vec<_>, Vec<_>) = both.into_iter().unzip();
                    let list = |l: Vec<Option<_>>| l.into_iter().flatten().collect::<Vec<_>>();
                    (false, moved, unpaired(&list(now), &list(before)))
                }
                Err(_) => {
                    let all = concordia_core::wide::collect(count, now);
                    *accel = Accel::build(proxies.clone(), all);
                    (true, count, Vec::new())
                }
            }
        } else {
            let all = concordia_core::wide::collect(count, now);
            let was = if self.stale { &[] } else { accel.instances() };
            let other = |a: &[Instance], b: &[Instance]| {
                concordia_core::wide::filter_map(a.len(), |i| {
                    (b.get(i) != Some(&a[i])).then(|| reached(&a[i])).flatten()
                })
            };
            let changed = unpaired(&other(&all, was), &other(was, &all));
            let moves = concordia_core::wide::filter_map(if counted { count } else { 0 }, |i| {
                (was[i] != all[i]).then_some((i as u32, all[i].world))
            });
            let refit = match walk {
                Walk::Software => {
                    counted
                        && was.iter().zip(&all).all(|(a, b)| a.mesh == b.mesh)
                        && accel.set_transforms(&moves).is_ok()
                }
                Walk::Hardware => !self.stale && accel.replace(all.clone()).is_ok(),
            };
            if !refit {
                *accel = Accel::build(proxies.clone(), all);
            }
            let moved = if refit && counted { moves.len() } else { count };
            (!refit, moved, changed)
        };
        self.stale = false;
        if materials != self.instance_materials || !counted || moved > 0 {
            self.revise();
        }
        self.instance_materials = materials;
        UpdateReport {
            rebuilt,
            moved,
            skipped: 0,
            changed,
        }
    }

    /// `reference`'s look index (the fallback's when GI doesn't know it).
    fn look_of(&mut self, reference: &AssetRef) -> u32 {
        if let Some(&i) = self.materials.get(reference) {
            return i;
        }
        *self.fallback.get_or_insert_with(|| {
            self.looks.push(FALLBACK);
            (self.looks.len() - 1) as u32
        })
    }

    /// Changes whenever a proxy is added or replaced.
    pub fn mesh_version(&self) -> u64 {
        self.mesh_version
    }

    /// Whether `reference` has a proxy.
    pub fn has_mesh(&self, reference: &AssetRef) -> bool {
        self.meshes.contains_key(reference)
    }

    /// The structure rays are traced against.
    pub fn accel(&self) -> &Accel {
        &self.accel
    }

    /// Per placed instance, its material's index in [`Self::looks`].
    pub fn instance_materials(&self) -> &[u32] {
        &self.instance_materials
    }

    /// Every material's look, by index.
    pub fn looks(&self) -> &[GiLook] {
        &self.looks
    }
}
