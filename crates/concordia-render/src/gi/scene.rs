//! What GI's rays see: simplified proxy meshes, one look per material, and the instances placed
//! this frame (refitted when only transforms change).

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicU64, Ordering};

use concordia_assets::{AssetRef, Material, MaterialNode, MeshData};
use concordia_bvh::{Accel, Bvh, Triangle};
use concordia_core::math::{Mat4, Vec3};

use super::GiError;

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
    /// What the instance level was built over: (proxy, world) per instance.
    placed: Vec<(u32, Mat4)>,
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

/// An instance's mesh and material.
type Kind<'a> = (&'a AssetRef, &'a AssetRef);

/// The placements of `now` and of `before` that aren't the same at the same index.
#[allow(clippy::type_complexity)]
fn differing(now: &[(u32, Mat4)], before: &[(u32, Mat4)]) -> (Vec<(u32, Mat4)>, Vec<(u32, Mat4)>) {
    let other = |a: &[(u32, Mat4)], b: &[(u32, Mat4)]| -> Vec<(u32, Mat4)> {
        let paired = a.iter().zip(b).filter(|(x, y)| x != y).map(|(x, _)| *x);
        paired.chain(a.iter().skip(b.len()).copied()).collect()
    };
    (other(now, before), other(before, now))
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

impl GiScene {
    /// The draws of `world` it places, by instance.
    pub(crate) fn placed_draws(&self, world: &crate::RenderWorld) -> Vec<u32> {
        // Neighbours usually share their mesh.
        let mut last: Option<(&AssetRef, bool)> = None;
        let mut out = Vec::with_capacity(world.draws.len());
        for (i, draw) in world.draws.iter().enumerate() {
            let known = match last {
                Some((mesh, known)) if *mesh == draw.mesh => known,
                _ => self.has_mesh(&draw.mesh),
            };
            last = Some((&draw.mesh, known));
            if known {
                out.push(i as u32);
            }
        }
        out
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
        self.placed.clear();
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
        self.placed.clear();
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
        self.place(instances.iter().map(|i| (&i.mesh, &i.material, i.world)))
    }

    /// [`GiScene::update`] from each instance's mesh, material and placement.
    pub(crate) fn place<'a>(
        &mut self,
        instances: impl Iterator<Item = (&'a AssetRef, &'a AssetRef, Mat4)>,
    ) -> UpdateReport {
        let mut placed = Vec::with_capacity(instances.size_hint().0);
        let mut materials = Vec::with_capacity(instances.size_hint().0);
        let mut skipped = 0;
        // Neighbours usually share their mesh and material.
        let mut last: Option<(Kind<'_>, Option<(u32, u32)>)> = None;
        for (mesh, material, world) in instances {
            let known = match last {
                // One kind's draws name the same allocation.
                Some((kind, known))
                    if std::ptr::eq(kind.0, mesh) && std::ptr::eq(kind.1, material)
                        || kind == (mesh, material) =>
                {
                    known
                }
                _ => self
                    .meshes
                    .get(mesh)
                    .copied()
                    .map(|m| (m, self.look_of(material))),
            };
            last = Some(((mesh, material), known));
            match known {
                Some((proxy, look)) => {
                    placed.push((proxy, world));
                    materials.push(look);
                }
                None => skipped += 1,
            }
        }
        if materials != self.instance_materials || placed != self.placed {
            self.revise();
        }
        self.instance_materials = materials;
        let same = placed.len() == self.placed.len()
            && placed.iter().zip(&self.placed).all(|(a, b)| a.0 == b.0);
        let moves: Vec<(u32, Mat4)> = if same {
            placed
                .iter()
                .zip(&self.placed)
                .enumerate()
                .filter(|(_, (a, b))| a.1 != b.1)
                .map(|(k, (a, _))| (k as u32, a.1))
                .collect()
        } else {
            Vec::new()
        };
        let refit = same && self.accel.set_transforms(&moves).is_ok();
        if !refit {
            self.accel = Accel::build(
                self.proxies.clone(),
                placed
                    .iter()
                    .map(|&(mesh, world)| concordia_bvh::Instance { mesh, world })
                    .collect(),
            );
        }
        let moved = if refit { moves.len() } else { placed.len() };
        let changed = self.changed_bounds(&placed);
        self.placed = placed;
        UpdateReport {
            rebuilt: !refit,
            moved,
            skipped,
            changed,
        }
    }

    /// The world bounds of the placements in `placed` or `self.placed` but not both (by mesh and
    /// exact transform, counting repeats).
    fn changed_bounds(&self, placed: &[(u32, Mat4)]) -> Vec<(Vec3, Vec3)> {
        let key = |&(mesh, world): &(u32, Mat4)| (mesh, world.to_cols_array().map(f32::to_bits));
        // A placement where it was last frame is in both: only the others need counting.
        let (now, before) = differing(placed, &self.placed);
        let mut count: HashMap<(u32, [u32; 16]), i64> = HashMap::new();
        for p in &now {
            *count.entry(key(p)).or_default() += 1;
        }
        for p in &before {
            *count.entry(key(p)).or_default() -= 1;
        }
        let mut changed = Vec::new();
        for (side, list) in [(1, now), (-1, before)] {
            for p in &list {
                let left = count.get_mut(&key(p));
                if let Some(n) = left.filter(|n| **n * side > 0) {
                    *n -= side;
                    changed.extend(self.world_bounds(*p));
                }
            }
        }
        changed
    }

    /// Placement `(mesh, world)`'s world-space bounds (`None` for an unknown mesh).
    fn world_bounds(&self, (mesh, world): (u32, Mat4)) -> Option<(Vec3, Vec3)> {
        let (lo, hi) = self.proxies.get(mesh as usize)?.bounds();
        let corners = (0..8).map(|i| {
            let pick = |bit: u32, a: f32, b: f32| if i & bit == 0 { a } else { b };
            world.transform_point3(Vec3::new(
                pick(1, lo.x, hi.x),
                pick(2, lo.y, hi.y),
                pick(4, lo.z, hi.z),
            ))
        });
        Some(corners.fold(
            (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY)),
            |(a, b), c| (a.min(c), b.max(c)),
        ))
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
