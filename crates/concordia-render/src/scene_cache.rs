//! Incremental extraction: the engine side keeps each entity's render items and sends only what
//! changed ([`SceneCache`]); the render side keeps the mirror and re-assembles it on change
//! ([`RenderScene`]). Both agree with a full [`RenderWorld::extract`].

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use concordia_anim::PoseSource;
use concordia_core::id::EntityId;
use concordia_core::math::Mat4;
use concordia_scene::builtin::Parent;
use concordia_terra::World;

use crate::{EntityItems, RenderWorld};

/// Render items by entity (entities with a `Transform`, and environments), in id order.
pub type SceneItems = BTreeMap<EntityId, EntityItems>;

/// What the render side must apply to catch up with a world.
#[derive(Debug, Clone, PartialEq)]
pub enum SceneDelta {
    /// Everything (a new world, or history too old to diff).
    Full(SceneItems),
    /// New or changed entities, and entities no longer rendered.
    Changes {
        /// Changed entities' new items.
        upserts: Vec<(EntityId, EntityItems)>,
        /// Entities to drop.
        removed: Vec<EntityId>,
    },
}

/// The engine side: the items last sent for one world.
#[derive(Debug, Default)]
pub struct SceneCache {
    world: Option<u64>,
    tick: u64,
    /// The pose source's generation at the last update.
    poses: u64,
    items: SceneItems,
    /// The hierarchy of every entity seen, rendered or not (an inactive subtree comes back
    /// whole).
    children: BTreeMap<EntityId, BTreeSet<EntityId>>,
    parents: BTreeMap<EntityId, EntityId>,
}

impl SceneCache {
    /// Brings the cache up to date with `world` and returns what changed.
    pub fn update(&mut self, world: &World) -> SceneDelta {
        self.update_with(world, None)
    }

    /// [`SceneCache::update`] asking `poses` for poses the world doesn't hold (edit views); a
    /// new generation of `poses` extracts everything again.
    pub fn update_with(&mut self, world: &World, poses: Option<&dyn PoseSource>) -> SceneDelta {
        let generation = poses.map_or(0, |p| p.generation());
        let same = self.world == Some(world.identity()) && self.poses == generation;
        let changes = same.then(|| world.changes_since(self.tick)).flatten();
        self.tick = world.change_tick();
        self.poses = generation;
        let Some(changes) = changes else {
            return self.rebuild(world, poses);
        };
        let mut dirty: BTreeSet<EntityId> = changes.changed.into_iter().collect();
        for id in &changes.despawned {
            dirty.insert(*id);
        }
        let roots: Vec<EntityId> = dirty.iter().copied().collect();
        for id in roots {
            self.descendants(id, &mut dirty);
        }
        let (mut upserts, mut removed) = (Vec::new(), Vec::new());
        for id in dirty {
            self.link(id, world.get::<Parent>(id).map(|p| p.0));
            match crate::extract::placement(world, id) {
                Some(matrix) => {
                    let items = EntityItems::extract_with(world, id, matrix, poses);
                    let sent = instance_patch(world, id, self.items.get(&id), &items);
                    self.items.insert(id, items.clone());
                    upserts.push((id, sent.unwrap_or(items)));
                }
                None => {
                    if self.items.remove(&id).is_some() {
                        removed.push(id);
                    }
                }
            }
        }
        SceneDelta::Changes { upserts, removed }
    }

    fn rebuild(&mut self, world: &World, poses: Option<&dyn PoseSource>) -> SceneDelta {
        self.world = Some(world.identity());
        self.items.clear();
        self.children.clear();
        self.parents.clear();
        for (id, parent) in world.iter::<Parent>() {
            self.link(id, Some(parent.0));
        }
        let activity = concordia_scene::builtin::Activity::of(world);
        for (id, matrix) in crate::extract::placements(world, &activity) {
            let drawn = activity.is_drawn(id);
            let items = EntityItems::extract_shown(world, id, matrix, poses, drawn);
            self.items.insert(id, items);
        }
        SceneDelta::Full(self.items.clone())
    }

    /// Adds every (known) descendant of `id` to `out`.
    fn descendants(&self, id: EntityId, out: &mut BTreeSet<EntityId>) {
        let mut stack = vec![id];
        let mut seen = BTreeSet::from([id]);
        while let Some(next) = stack.pop() {
            for &child in self.children.get(&next).into_iter().flatten() {
                if seen.insert(child) {
                    out.insert(child);
                    stack.push(child);
                }
            }
        }
    }

    /// Records `id`'s parent (`None`: a root, or despawned).
    fn link(&mut self, id: EntityId, parent: Option<EntityId>) {
        if let Some(old) = self.parents.remove(&id)
            && let Some(siblings) = self.children.get_mut(&old)
        {
            siblings.remove(&id);
        }
        if let Some(parent) = parent {
            self.children.entry(parent).or_default().insert(id);
            self.parents.insert(id, parent);
        }
    }
}

/// `now` carrying only the instances changed since `before` was sent (M21 21.11), when the
/// component's journal can tell; `None`: send `now` whole.
fn instance_patch(
    world: &World,
    id: EntityId,
    before: Option<&EntityItems>,
    now: &EntityItems,
) -> Option<EntityItems> {
    let seen = before?.instanced.as_ref()?.stamp;
    let instanced = now.instanced.as_ref()?;
    let mesh = world.get::<concordia_assets::InstancedMesh>(id)?;
    let changed = mesh.edits.since(seen)?;
    Some(EntityItems {
        instanced: Some(instanced.patch_of(mesh, changed)),
        ..now.clone()
    })
}

/// `new` with its instances placed (M21 21.11): an instance patch merged into the instances
/// `old` holds, and the placements `old` had brought up to date where the patch (or nothing)
/// changed them.
fn merge_patch(old: Option<EntityItems>, mut new: EntityItems) -> EntityItems {
    let before = old.and_then(|o| o.instanced);
    let Some(instanced) = &mut new.instanced else {
        return new;
    };
    let changed = match instanced.rows.whole() {
        Some(rows) => {
            let same = before
                .as_ref()
                .and_then(|b| b.rows.whole())
                .is_some_and(|b| Arc::ptr_eq(b, rows));
            same.then_some(0..0)
        }
        None => {
            let base = before.as_ref().map(|b| b.rows.clone());
            match base.and_then(|b| instanced.rows.patched(b)) {
                Some((rows, range)) => {
                    instanced.rows = rows;
                    Some(range)
                }
                None => {
                    tracing::warn!(target: "concordia::render", "an instance patch arrived without its instances; dropped");
                    new.instanced = None;
                    return new;
                }
            }
        }
    };
    instanced.place(before, changed);
    new
}

/// `items` for blending from: an instanced mesh keeps only its placement matrix, so the
/// instances stay held once and edits update them in place.
fn without_instances(items: &EntityItems) -> EntityItems {
    let mut out = items.clone();
    if let Some(i) = &mut out.instanced {
        i.rows = crate::InstanceRows::Whole(Arc::default());
        i.placed = None;
    }
    out
}

/// The render side: the mirror of a [`SceneCache`], assembled into a [`RenderWorld`] on demand.
/// For a playing world it also keeps the previous tick's items of what moved, to draw between
/// ticks ([`RenderScene::world_at`]).
#[derive(Debug, Default)]
pub struct RenderScene {
    items: SceneItems,
    world: RenderWorld,
    stale: bool,
    previous: SceneItems,
    /// Simulated seconds of the latest update (material shader graphs' time).
    time: f32,
}

impl RenderScene {
    /// Sets the simulated seconds the scene's worlds carry.
    pub fn set_time(&mut self, time: f32) {
        self.time = time;
        self.world.time = time;
    }

    /// Applies the delta of a new simulation tick, remembering the moved entities' previous items.
    pub fn apply_tick(&mut self, delta: SceneDelta) {
        self.previous.clear();
        if let SceneDelta::Changes { upserts, .. } = &delta {
            for (id, _) in upserts {
                if let Some(old) = self.items.get(id) {
                    self.previous.insert(*id, without_instances(old));
                }
            }
        }
        self.apply(delta);
    }

    /// The scene `alpha` of the way from the previous tick to the latest (clamped to [0, 1]).
    pub fn world_at(&self, alpha: f32) -> RenderWorld {
        let alpha = if alpha.is_finite() {
            alpha.clamp(0.0, 1.0)
        } else {
            1.0
        };
        let mut world = RenderWorld::assemble_owned(self.items.iter().map(|(id, now)| {
            match self.previous.get(id) {
                Some(before) => blend(before, now, alpha),
                None => now.clone(),
            }
        }));
        world.time = self.time;
        world
    }

    /// Applies a delta from the engine side.
    pub fn apply(&mut self, delta: SceneDelta) {
        match delta {
            SceneDelta::Full(items) => {
                self.items = items;
                for item in self.items.values_mut() {
                    item.instanced.iter_mut().for_each(|i| i.ensure_placed());
                }
            }
            SceneDelta::Changes { upserts, removed } => {
                if upserts.is_empty() && removed.is_empty() {
                    return;
                }
                // The stale world's hold on placements goes, so edits update them in place.
                self.world.instanced.clear();
                for id in removed {
                    self.items.remove(&id);
                }
                for (id, items) in upserts {
                    let merged = merge_patch(self.items.remove(&id), items);
                    self.items.insert(id, merged);
                }
            }
        }
        self.stale = true;
    }

    /// The current render world.
    pub fn world(&mut self) -> &RenderWorld {
        if self.stale {
            self.world = RenderWorld::assemble(self.items.values());
            self.world.time = self.time;
            self.stale = false;
        }
        &self.world
    }
}

/// `now`'s items with their transforms `alpha` of the way from `before`'s.
fn blend(before: &EntityItems, now: &EntityItems, alpha: f32) -> EntityItems {
    let mut out = now.clone();
    if let (Some(a), Some(b)) = (&before.draw, &mut out.draw) {
        b.world = lerp_matrix(a.world, b.world, alpha);
        if let (Some(c), Some(d)) = (&a.cloth, &mut b.cloth) {
            *d = d.blended(c, alpha);
        }
    }
    if let (Some(draw), Some(overlay)) = (&out.draw, &mut out.overlay) {
        overlay.world = draw.world;
        overlay.cloth.clone_from(&draw.cloth);
    }
    if let (Some(a), Some(b)) = (&before.pose, &mut out.pose) {
        b.world = lerp_matrix(a.world, b.world, alpha);
        if let Ok(pose) = a.pose.lerp(&b.pose, alpha) {
            b.pose = pose;
        }
    }
    if let (Some(a), Some(b)) = (&before.pieces, &mut out.pieces) {
        b.world = lerp_matrix(a.world, b.world, alpha);
        for draw in &mut b.draws {
            draw.world = b.world;
        }
    }
    if let (Some(a), Some(b)) = (&before.instanced, &mut out.instanced)
        && a.draw.world != b.draw.world
    {
        b.draw.world = lerp_matrix(a.draw.world, b.draw.world, alpha);
        b.placed = None;
    }
    if let (Some(a), Some(b)) = (&before.camera, &mut out.camera) {
        b.world = lerp_matrix(a.world, b.world, alpha);
    }
    if let (Some(a), Some(b)) = (&before.decal, &mut out.decal) {
        b.world = lerp_matrix(a.world, b.world, alpha);
    }
    if let (Some(a), Some(b)) = (&before.light, &mut out.light) {
        b.direction = a
            .direction
            .lerp(b.direction, alpha)
            .normalize_or(b.direction);
    }
    for (a, b) in before.punctual.iter().zip(out.punctual.iter_mut()) {
        b.position = a.position.lerp(b.position, alpha);
        b.direction = a
            .direction
            .lerp(b.direction, alpha)
            .normalize_or(b.direction);
    }
    out
}

/// Interpolates scale and translation linearly and rotation spherically.
fn lerp_matrix(a: Mat4, b: Mat4, alpha: f32) -> Mat4 {
    let (sa, ra, ta) = a.to_scale_rotation_translation();
    let (sb, rb, tb) = b.to_scale_rotation_translation();
    Mat4::from_scale_rotation_translation(
        sa.lerp(sb, alpha),
        ra.slerp(rb, alpha),
        ta.lerp(tb, alpha),
    )
}
