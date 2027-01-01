//! Instanced meshes in the render snapshot (M21 21.11, Unreal's Instanced and Hierarchical
//! Instanced Static Mesh): an `InstancedMesh` entity's instances are kept as one shared buffer
//! with their placements cached ([`PlacedInstances`]: world matrices, clusters of
//! [`CLUSTER_SIZE`] and groups of [`GROUP_SIZE`] clusters), rebuilt only where an edit or the
//! entity's transform changed them. Each frame, groups and clusters are tested against the views
//! that need them (the camera, and the shadows falling into it) and only the instances of the
//! clusters that pass become draws, so batching, both raster paths, shadows, motion vectors and
//! GI see ordinary draws while culled clusters cost nothing per instance.

use std::ops::Range;
use std::sync::Arc;

use concordia_assets::{InstanceStamp, InstancedMesh, MaterialParams, MeshInstance};
use concordia_core::id::EntityId;
use concordia_core::math::{Mat4, Vec3};

use crate::cull::{Coverage, Frustum};
use crate::{DrawItem, DrawKind};

/// Instances per cluster.
pub const CLUSTER_SIZE: usize = 64;

/// Clusters per group (the hierarchy's second level).
pub const GROUP_SIZE: usize = 32;

/// Which instance a draw is, and how it is shaded.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DrawInstance {
    /// Its index in the component.
    pub index: u32,
    /// Linear colour multiplying the vertex colour.
    pub color: [f32; 4],
    /// Its cluster in this frame's [`crate::RenderWorld::instance_clusters`].
    pub cluster: u32,
}

/// An entity's instances: everything, or (in a scene delta) only a changed range.
#[derive(Debug, Clone, PartialEq)]
pub enum InstanceRows {
    /// Every instance.
    Whole(Arc<Vec<MeshInstance>>),
    /// Instances `first..first + rows.len()` changed; there are now `len`.
    Patch {
        /// The first changed.
        first: u32,
        /// Their new values.
        rows: Vec<MeshInstance>,
        /// How many there are now.
        len: u32,
    },
}

impl InstanceRows {
    /// How many instances the rows carry (a patch's changed ones).
    pub fn carried(&self) -> usize {
        match self {
            Self::Whole(rows) => rows.len(),
            Self::Patch { rows, .. } => rows.len(),
        }
    }

    /// The whole rows, if these are.
    pub fn whole(&self) -> Option<&Arc<Vec<MeshInstance>>> {
        match self {
            Self::Whole(rows) => Some(rows),
            Self::Patch { .. } => None,
        }
    }

    /// `self` (a patch) applied to `base` (in place when nothing else holds it) and the range it
    /// changed; `None` when `self` is whole or `base` isn't.
    pub(crate) fn patched(&self, base: InstanceRows) -> Option<(InstanceRows, Range<u32>)> {
        let (Self::Patch { first, rows, len }, Self::Whole(mut all)) = (self, base) else {
            return None;
        };
        let v = Arc::make_mut(&mut all);
        v.resize(*len as usize, MeshInstance::default());
        let first = (*first as usize).min(v.len());
        let end = (first + rows.len()).min(v.len());
        v[first..end].copy_from_slice(&rows[..end - first]);
        Some((Self::Whole(all), first as u32..end as u32))
    }
}

/// Where an entity's drawn instances are (world matrices) and their clusters' and groups' bounds;
/// kept between frames and brought up to date only where instances or the entity moved.
#[derive(Debug, Clone, Default)]
pub struct PlacedInstances {
    worlds: Vec<Mat4>,
    clusters: Vec<InstanceCluster>,
    groups: Vec<InstanceCluster>,
}

impl PlacedInstances {
    /// The placements of `drawn` under `matrix`.
    fn build(matrix: &Mat4, drawn: &[MeshInstance]) -> Self {
        let mut placed = Self::default();
        placed.update(matrix, drawn, 0..drawn.len());
        placed
    }

    /// Brings the placements to `drawn` where only `changed` instances (and any past the old
    /// count) differ from those last placed.
    fn update(&mut self, matrix: &Mat4, drawn: &[MeshInstance], changed: Range<usize>) {
        let (old, n) = (self.worlds.len(), drawn.len());
        let resized = old != n;
        let lo = match resized {
            true => changed.start.min(old.min(n)),
            false => changed.start,
        };
        let hi = match n > old {
            true => n,
            false => changed.end.min(n),
        };
        self.worlds.resize(n, Mat4::IDENTITY);
        for k in lo.min(hi)..hi {
            self.worlds[k] = *matrix * drawn[k].matrix();
        }
        let first = lo / CLUSTER_SIZE;
        let end = match resized {
            true => n.div_ceil(CLUSTER_SIZE),
            false => hi.div_ceil(CLUSTER_SIZE),
        };
        let clusters = self.worlds.chunks(CLUSTER_SIZE).len();
        self.clusters.resize(clusters, InstanceCluster::EMPTY);
        let worlds = &self.worlds;
        for (c, cluster) in self.clusters.iter_mut().enumerate().take(end).skip(first) {
            let members = &worlds[c * CLUSTER_SIZE..((c + 1) * CLUSTER_SIZE).min(n)];
            *cluster = InstanceCluster::of(members);
        }
        let groups = clusters.div_ceil(GROUP_SIZE);
        self.groups.resize(groups, InstanceCluster::EMPTY);
        let all = &self.clusters;
        let group_end = end.div_ceil(GROUP_SIZE).max(match resized {
            true => groups,
            false => 0,
        });
        for (g, group) in self
            .groups
            .iter_mut()
            .enumerate()
            .take(group_end)
            .skip(first / GROUP_SIZE)
        {
            let members = &all[g * GROUP_SIZE..((g + 1) * GROUP_SIZE).min(clusters)];
            *group = members
                .iter()
                .fold(InstanceCluster::EMPTY, |a, b| a.union(b));
        }
    }

    /// The drawn instances' world matrices.
    pub fn worlds(&self) -> &[Mat4] {
        &self.worlds
    }

    /// The clusters' bounds.
    pub fn clusters(&self) -> &[InstanceCluster] {
        &self.clusters
    }
}

/// One entity's instanced mesh, as extracted.
#[derive(Debug, Clone)]
pub struct InstancedItems {
    /// What every instance draws (its `world` is the entity's matrix).
    pub draw: DrawItem,
    /// The instances.
    pub rows: InstanceRows,
    /// How many of the first are drawn (none: all).
    pub visible: Option<u32>,
    /// The component's edit stamp when extracted.
    pub stamp: InstanceStamp,
    /// The drawn instances' placements (render side; none until placed).
    pub placed: Option<Arc<PlacedInstances>>,
}

impl PartialEq for InstancedItems {
    /// Equal values (placements follow from them).
    fn eq(&self, other: &Self) -> bool {
        self.draw == other.draw
            && self.rows == other.rows
            && self.visible == other.visible
            && self.stamp == other.stamp
    }
}

impl InstancedItems {
    /// `mesh`'s items for `entity` at `matrix`, drawing like `template`; `None` (logged) when
    /// its values are invalid.
    pub(crate) fn of(entity: EntityId, mesh: &InstancedMesh, template: DrawItem) -> Option<Self> {
        if let Err(e) = mesh.validate() {
            tracing::warn!(target: "concordia::render", %entity, error = %e, "InstancedMesh not drawn");
            return None;
        }
        Some(Self {
            draw: template,
            rows: InstanceRows::Whole(Arc::new(mesh.instances.clone())),
            visible: mesh.visible,
            stamp: mesh.edits.stamp(),
            placed: None,
        })
    }

    /// The same items carrying only `changed` of `mesh`'s instances.
    pub(crate) fn patch_of(&self, mesh: &InstancedMesh, changed: Range<u32>) -> Self {
        let len = mesh.instances.len();
        let start = (changed.start as usize).min(len);
        let end = (changed.end as usize).clamp(start, len);
        Self {
            rows: InstanceRows::Patch {
                first: start as u32,
                rows: mesh.instances[start..end].to_vec(),
                len: len as u32,
            },
            placed: None,
            ..self.clone()
        }
    }

    /// The drawn instances (none for a patch).
    fn drawn(&self) -> &[MeshInstance] {
        let Some(all) = self.rows.whole() else {
            return &[];
        };
        let n = self
            .visible
            .map_or(all.len(), |v| (v as usize).min(all.len()));
        &all[..n]
    }

    /// How many instances are drawn.
    pub fn drawn_count(&self) -> usize {
        self.drawn().len()
    }

    /// Places the instances: from `before`'s placements where only `changed` differs and the
    /// entity didn't move, else from scratch.
    pub(crate) fn place(&mut self, before: Option<Self>, changed: Option<Range<u32>>) {
        if self.rows.whole().is_none() {
            return;
        }
        let reusable = before
            .filter(|b| b.draw.world == self.draw.world)
            .and_then(|b| b.placed)
            .zip(changed);
        let placed = match reusable {
            Some((mut placed, r)) => {
                let range = r.start as usize..r.end as usize;
                Arc::make_mut(&mut placed).update(&self.draw.world, self.drawn(), range);
                placed
            }
            None => Arc::new(PlacedInstances::build(&self.draw.world, self.drawn())),
        };
        self.placed = Some(placed);
    }

    /// Places the instances from scratch unless they are placed.
    pub(crate) fn ensure_placed(&mut self) {
        if self.placed.is_none() {
            self.place(None, None);
        }
    }

    /// Appends a draw for each instance of cluster `c` to `draws`, naming `frame_cluster`.
    fn push_cluster(
        &self,
        placed: &PlacedInstances,
        c: usize,
        frame_cluster: u32,
        draws: &mut Vec<DrawItem>,
    ) {
        let base = &self.draw;
        let start = c * CLUSTER_SIZE;
        let end = (start + CLUSTER_SIZE).min(placed.worlds.len());
        let drawn = self.drawn();
        for k in start..end {
            let inst = &drawn[k];
            draws.push(DrawItem {
                world: placed.worlds[k],
                kind: kind_of(&base.kind, inst),
                instance: Some(DrawInstance {
                    index: k as u32,
                    color: inst.color,
                    cluster: frame_cluster,
                }),
                ..base.clone()
            });
        }
    }
}

/// An instance's kind: `base` itself unless the instance's custom data differs.
fn kind_of(base: &Arc<DrawKind>, inst: &MeshInstance) -> Arc<DrawKind> {
    if inst.custom == base.params.as_ref().map_or([0.0; 4], |p| p.custom) {
        return base.clone();
    }
    Arc::new(DrawKind {
        params: params_of(base.params.as_ref(), inst),
        ..(**base).clone()
    })
}

/// An instance's material parameters: the entity's, with the instance's custom data.
fn params_of(
    entity: Option<&Arc<MaterialParams>>,
    inst: &MeshInstance,
) -> Option<Arc<MaterialParams>> {
    if inst.custom == [0.0; 4] && entity.is_none_or(|p| p.custom == [0.0; 4]) {
        return entity.cloned();
    }
    let mut params = entity.map_or_else(MaterialParams::default, |p| (**p).clone());
    params.custom = inst.custom;
    Some(Arc::new(params))
}

/// The bounds of a cluster's instance origins and their largest scale (HISM's cluster bounds).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct InstanceCluster {
    /// The lowest origin.
    pub lo: Vec3,
    /// The highest origin.
    pub hi: Vec3,
    /// The largest axis scale of any instance.
    pub scale: f32,
}

impl InstanceCluster {
    const EMPTY: Self = Self {
        lo: Vec3::splat(f32::INFINITY),
        hi: Vec3::splat(f32::NEG_INFINITY),
        scale: 0.0,
    };

    /// The bounds of instances placed at `worlds`.
    fn of(worlds: &[Mat4]) -> Self {
        worlds.iter().fold(Self::EMPTY, |mut b, world| {
            let origin = world.w_axis.truncate();
            b.lo = b.lo.min(origin);
            b.hi = b.hi.max(origin);
            b.scale = b.scale.max(crate::cull::max_scale(world));
            b
        })
    }

    fn union(&self, other: &Self) -> Self {
        Self {
            lo: self.lo.min(other.lo),
            hi: self.hi.max(other.hi),
            scale: self.scale.max(other.scale),
        }
    }

    /// The world box holding its instances of a mesh whose local bounds are `lo..hi`, padded by
    /// `pad` (an instance's World Position Offset reach for its largest axis scale and the
    /// mesh's radius, in world units; M21 21.84).
    fn world_box(&self, bounds: (Vec3, Vec3), pad: &dyn Fn(f32, f32) -> f32) -> (Vec3, Vec3) {
        let radius = crate::cull::radius(bounds);
        let reach = radius * self.scale + pad(self.scale, radius);
        (self.lo - Vec3::splat(reach), self.hi + Vec3::splat(reach))
    }

    /// Where its instances of a mesh whose local bounds are `lo..hi` lie against `frustum`.
    pub(crate) fn coverage(&self, frustum: &Frustum, bounds: (Vec3, Vec3)) -> Coverage {
        let (lo, hi) = self.world_box(bounds, &|_, _| 0.0);
        frustum.classify(lo, hi)
    }
}

/// What a frame needs instances for: the camera's view, and shadows that may fall into it.
pub(crate) struct InstanceViews {
    /// The camera's frustum.
    pub(crate) camera: Frustum,
    /// The sun's travel direction and how far its shadows reach, when it casts.
    pub(crate) sun: Option<(Vec3, f32)>,
    /// Shadowed point and spot lights the camera sees (centre, range).
    pub(crate) lamps: Vec<(Vec3, f32)>,
}

impl InstanceViews {
    /// Whether the world box `lo..hi` may be seen or shadow what is: `None` when it may not,
    /// else its coverage of the camera.
    fn needs(&self, (lo, hi): (Vec3, Vec3), casts: bool) -> Option<Coverage> {
        let seen = self.camera.classify(lo, hi);
        if seen != Coverage::Outside || !casts {
            return (seen != Coverage::Outside).then_some(seen);
        }
        let swept = self.sun.is_some_and(|(dir, reach)| {
            let far = (lo + dir * reach, hi + dir * reach);
            self.camera.classify(lo.min(far.0), hi.max(far.1)) != Coverage::Outside
        });
        let lit = self.lamps.iter().any(|(c, r)| {
            let nearest = c.clamp(lo, hi);
            nearest.distance_squared(*c) <= r * r
        });
        (swept || lit).then_some(Coverage::Outside)
    }
}

/// Totals of one frame's instance expansion.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Expanded {
    /// Instances of every instanced mesh.
    pub(crate) instances: u64,
    /// Their clusters.
    pub(crate) clusters: u64,
    /// Clusters no view needed (nothing per instance ran for them).
    pub(crate) clusters_culled: u64,
    /// Instances that became draws.
    pub(crate) drawn: u64,
}

/// Appends to `world` a draw for each instance of each cluster `views` need, with the clusters
/// in `world.instance_clusters`; `bounds` gives a mesh's local bounds and `pad` a material's
/// World Position Offset reach for an instance's largest axis scale and its mesh's radius (an
/// unknown mesh draws nothing; M21 21.84).
pub(crate) fn expand(
    world: &mut crate::RenderWorld,
    views: &InstanceViews,
    bounds: &dyn Fn(&concordia_assets::AssetRef) -> Option<(Vec3, Vec3)>,
    pad: &dyn Fn(&concordia_assets::AssetRef, f32, f32) -> f32,
) -> Expanded {
    let mut out = Expanded::default();
    let sets = std::mem::take(&mut world.instanced);
    for set in &sets {
        let Some(placed) = set.placed.as_deref() else {
            continue;
        };
        out.instances += placed.worlds.len() as u64;
        out.clusters += placed.clusters.len() as u64;
        let Some(local) = bounds(&set.draw.mesh) else {
            continue;
        };
        let material = &set.draw.material;
        let reach = |scale: f32, radius: f32| pad(material, scale, radius);
        let casts = set.draw.cast_shadows;
        for (g, group) in placed.groups.iter().enumerate() {
            let range = g * GROUP_SIZE..((g + 1) * GROUP_SIZE).min(placed.clusters.len());
            if views.needs(group.world_box(local, &reach), casts).is_none() {
                out.clusters_culled += range.len() as u64;
                continue;
            }
            for c in range {
                let cluster = &placed.clusters[c];
                if views
                    .needs(cluster.world_box(local, &reach), casts)
                    .is_none()
                {
                    out.clusters_culled += 1;
                    continue;
                }
                let frame_cluster = world.instance_clusters.len() as u32;
                world.instance_clusters.push(*cluster);
                let before = world.draws.len();
                set.push_cluster(placed, c, frame_cluster, &mut world.draws);
                out.drawn += (world.draws.len() - before) as u64;
            }
        }
    }
    world.instanced = sets;
    out
}

/// Per-frame cluster coverages, computed on first use.
pub(crate) struct ClusterTest<'a> {
    frustum: &'a Frustum,
    clusters: &'a [InstanceCluster],
    seen: Vec<Option<Coverage>>,
}

impl<'a> ClusterTest<'a> {
    pub(crate) fn new(frustum: &'a Frustum, clusters: &'a [InstanceCluster]) -> Self {
        Self {
            frustum,
            clusters,
            seen: vec![None; clusters.len()],
        }
    }

    /// Whether `draw`, placed by `world` with local `bounds`, may be in view: its cluster's
    /// answer when the cluster is wholly in or out, else its own box test.
    pub(crate) fn sees(&mut self, draw: &DrawItem, world: &Mat4, bounds: (Vec3, Vec3)) -> bool {
        let cluster = draw
            .instance
            .map(|i| i.cluster as usize)
            .filter(|c| *c < self.clusters.len());
        let coverage = match cluster {
            Some(c) => {
                *self.seen[c].get_or_insert_with(|| self.clusters[c].coverage(self.frustum, bounds))
            }
            None => Coverage::Partial,
        };
        match coverage {
            Coverage::Outside => false,
            Coverage::Inside => true,
            Coverage::Partial => self.frustum.sees(world, bounds.0, bounds.1),
        }
    }
}

#[cfg(test)]
mod tests {
    use concordia_core::math::Quat;

    use super::*;

    fn row(n: usize, y: f32) -> Vec<MeshInstance> {
        (0..n)
            .map(|k| {
                concordia_assets::instance_trs(
                    Vec3::new(k as f32, y, 0.0),
                    Quat::IDENTITY,
                    Vec3::ONE,
                )
            })
            .collect()
    }

    /// Incremental updates (an edited range, growth, shrinking) give what a fresh build gives.
    #[test]
    fn updates_match_a_fresh_build() {
        let m = Mat4::from_translation(Vec3::new(1.0, 2.0, 3.0));
        let mut rows = row(5000, 0.0);
        let mut placed = PlacedInstances::build(&m, &rows);
        rows[1000..1010].copy_from_slice(&row(10, 7.0));
        placed.update(&m, &rows, 1000..1010);
        let fresh = PlacedInstances::build(&m, &rows);
        assert_eq!(
            (&placed.worlds, &placed.clusters, &placed.groups),
            (&fresh.worlds, &fresh.clusters, &fresh.groups)
        );
        rows.extend(row(100, 9.0));
        placed.update(&m, &rows, 5000..5100);
        let fresh = PlacedInstances::build(&m, &rows);
        assert_eq!(
            (&placed.worlds, &placed.clusters, &placed.groups),
            (&fresh.worlds, &fresh.clusters, &fresh.groups)
        );
        rows.truncate(2500);
        placed.update(&m, &rows, 2500..5100);
        let fresh = PlacedInstances::build(&m, &rows);
        assert_eq!(
            (&placed.worlds, &placed.clusters, &placed.groups),
            (&fresh.worlds, &fresh.clusters, &fresh.groups)
        );
        assert_eq!(placed.clusters.len(), 2500_usize.div_ceil(CLUSTER_SIZE));
        assert_eq!(
            placed.groups.len(),
            placed.clusters.len().div_ceil(GROUP_SIZE)
        );
    }
}
