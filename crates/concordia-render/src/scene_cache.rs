//! Incremental extraction: the engine side keeps each entity's render items and sends only what
//! changed ([`SceneCache`]); the render side keeps the mirror and re-assembles it on change
//! ([`RenderScene`]). Both agree with a full [`RenderWorld::extract`].

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use concordia_anim::PoseSource;
use concordia_core::id::EntityId;
use concordia_core::math::Mat4;
use concordia_scene::builtin::{Follow, Parent, Transform};
use concordia_terra::World;

use crate::extract::{Assembly, Rows};
use crate::{DrawItem, DrawKinds, EntityItems, RenderWorld};

/// Render items by entity (entities with a `Transform`, and environments), in id order.
pub type SceneItems = BTreeMap<EntityId, Box<EntityItems>>;

/// What the render side must apply to catch up with a world.
#[derive(Debug, Clone, PartialEq)]
pub enum SceneDelta {
    /// Everything (a new world, or history too old to diff).
    Full(SceneItems),
    /// New or changed entities, and entities no longer rendered.
    Changes {
        /// Changed entities' new items.
        upserts: Vec<(EntityId, Box<EntityItems>)>,
        /// Entities of which only the draws moved, and where to, in id order (M7 7.7).
        moved: Vec<(EntityId, Transform)>,
        /// Entities to drop.
        removed: Vec<EntityId>,
    },
}

impl SceneDelta {
    /// Nothing to apply.
    pub fn none() -> Self {
        Self::Changes {
            upserts: Vec::new(),
            moved: Vec::new(),
            removed: Vec::new(),
        }
    }
}

/// What the render side holds of one entity.
#[derive(Debug, Clone, Copy)]
struct Sent {
    /// Its instances, as far as they were sent.
    instances: Option<concordia_assets::InstanceStamp>,
    moves: Moves,
}

/// What the entity's `Transform` alone changing means.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Moves {
    /// Its items must be made again.
    Items,
    /// Its draws are at the new place, and nothing else.
    Draws,
    /// Nothing: it draws nothing.
    Nothing,
}

impl Sent {
    fn of(items: &EntityItems) -> Self {
        Self {
            instances: items.instanced.as_ref().map(|i| i.stamp),
            moves: match (items.only_draws(), &items.draw) {
                (false, _) => Moves::Items,
                (true, Some(_)) => Moves::Draws,
                (true, None) => Moves::Nothing,
            },
        }
    }
}

/// The engine side: what was last sent for one world.
#[derive(Debug, Default)]
pub struct SceneCache {
    world: Option<u64>,
    tick: u64,
    /// The pose source's generation at the last update.
    poses: u64,
    sent: BTreeMap<EntityId, Sent>,
    kinds: DrawKinds,
    /// The hierarchy of every entity seen, rendered or not (an inactive subtree comes back
    /// whole).
    family: Links,
    /// What each follows: it is drawn with its target's `PresentedOffset`.
    follows: Links,
}

/// Entities placed by another each, both ways round.
#[derive(Debug, Default)]
struct Links {
    /// What each places.
    places: BTreeMap<EntityId, BTreeSet<EntityId>>,
    placed_by: BTreeMap<EntityId, EntityId>,
}

impl Links {
    /// Records what places `id` (`None`: nothing, or `id` is despawned).
    fn set(&mut self, id: EntityId, by: Option<EntityId>) {
        if let Some(old) = self.placed_by.remove(&id)
            && let Some(placed) = self.places.get_mut(&old)
        {
            placed.remove(&id);
        }
        if let Some(by) = by {
            self.places.entry(by).or_default().insert(id);
            self.placed_by.insert(id, by);
        }
    }

    /// Everything `id` places.
    fn of(&self, id: EntityId) -> impl Iterator<Item = EntityId> + '_ {
        self.places.get(&id).into_iter().flatten().copied()
    }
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
        let inputs = concordia_terra::Inputs {
            read: &crate::extract::inputs(),
            entangled: &crate::extract::placed_by(),
        };
        let changes = same.then(|| world.changes_for::<Transform>(self.tick, inputs));
        self.tick = world.change_tick();
        self.poses = generation;
        let Some(changes) = changes.flatten() else {
            return self.rebuild(world, poses);
        };
        let mut dirty: BTreeSet<EntityId> = changes.changed.into_iter().collect();
        dirty.extend(&changes.despawned);
        let mut moved = self.sort_moved(changes.written, &mut dirty);
        for id in dirty.iter().copied().collect::<Vec<_>>() {
            self.descendants(id, &mut dirty);
        }
        if !dirty.is_empty() {
            moved.retain(|(id, _)| !dirty.contains(id));
        }
        let (mut upserts, mut removed) = (Vec::new(), Vec::new());
        let dirty: Vec<EntityId> = dirty.into_iter().collect();
        for &id in &dirty {
            self.link(world, id);
        }
        let extracted = concordia_core::wide::collect(dirty.len(), |i| {
            let matrix = crate::extract::placement(world, dirty[i])?;
            let items = EntityItems::extract_with(world, dirty[i], matrix, poses);
            Some(Box::new(items))
        });
        for (id, items) in dirty.into_iter().zip(extracted) {
            match items {
                Some(mut items) => {
                    self.kinds.share_items(&mut items);
                    let before = self.sent.insert(id, Sent::of(&items));
                    if let Some(patch) = instance_patch(world, id, before, &items) {
                        items.instanced = Some(patch);
                    }
                    upserts.push((id, items));
                }
                None => {
                    if self.sent.remove(&id).is_some() {
                        removed.push(id);
                    }
                }
            }
        }
        SceneDelta::Changes {
            upserts,
            moved,
            removed,
        }
    }

    /// Of the entities `written` somewhere new (in id order), those whose draws just move; the
    /// ones that must be extracted again, and those with children, join `dirty`.
    fn sort_moved(
        &self,
        mut written: Vec<(EntityId, Transform)>,
        dirty: &mut BTreeSet<EntityId>,
    ) -> Vec<(EntityId, Transform)> {
        let mut sent = self.sent.iter().peekable();
        written.retain(|(id, _)| {
            while sent.next_if(|(s, _)| *s < id).is_some() {}
            // One never sent is inactive: nothing of it is drawn.
            let Some((_, held)) = sent.next_if(|(s, _)| *s == id) else {
                return false;
            };
            if held.moves == Moves::Items || self.family.of(*id).next().is_some() {
                dirty.insert(*id);
                return false;
            }
            held.moves == Moves::Draws
        });
        written
    }

    fn rebuild(&mut self, world: &World, poses: Option<&dyn PoseSource>) -> SceneDelta {
        self.world = Some(world.identity());
        self.sent.clear();
        self.kinds = DrawKinds::default();
        (self.family, self.follows) = Default::default();
        for (id, parent) in world.iter::<Parent>() {
            self.family.set(id, Some(parent.0));
        }
        for (id, follow) in world.iter::<Follow>() {
            self.follows.set(id, follow.target);
        }
        let activity = concordia_scene::builtin::Activity::of(world);
        let mut all = SceneItems::new();
        for (id, matrix) in crate::extract::placements(world, &activity) {
            let drawn = activity.is_drawn(id);
            let mut items = Box::new(EntityItems::extract_shown(world, id, matrix, poses, drawn));
            self.kinds.share_items(&mut items);
            self.sent.insert(id, Sent::of(&items));
            all.insert(id, items);
        }
        SceneDelta::Full(all)
    }

    /// Adds every (known) entity `id` places, by hierarchy or by being followed, to `out`.
    fn descendants(&self, id: EntityId, out: &mut BTreeSet<EntityId>) {
        let mut stack = vec![id];
        let mut seen = BTreeSet::from([id]);
        while let Some(next) = stack.pop() {
            for placed in self.family.of(next).chain(self.follows.of(next)) {
                if seen.insert(placed) {
                    out.insert(placed);
                    stack.push(placed);
                }
            }
        }
    }

    /// Records what places `id` in `world` (nothing once it is despawned).
    fn link(&mut self, world: &World, id: EntityId) {
        self.family.set(id, world.get::<Parent>(id).map(|p| p.0));
        let target = world.get::<Follow>(id).and_then(|f| f.target);
        self.follows.set(id, target);
    }
}

/// `now`'s instances as only those changed since `before` was sent (M21 21.11), when the
/// component's journal can tell; `None`: send them whole.
fn instance_patch(
    world: &World,
    id: EntityId,
    before: Option<Sent>,
    now: &EntityItems,
) -> Option<crate::InstancedItems> {
    let seen = before?.instances?;
    let instanced = now.instanced.as_ref()?;
    let mesh = world.get::<concordia_assets::InstancedMesh>(id)?;
    let changed = mesh.edits.since(seen)?;
    Some(instanced.patch_of(mesh, changed))
}

/// `new` with its instances placed (M21 21.11): an instance patch merged into the instances
/// held `before`, and the placements those had brought up to date where the patch (or nothing)
/// changed them.
fn merge_patch(
    before: Option<crate::InstancedItems>,
    mut new: Box<EntityItems>,
) -> Box<EntityItems> {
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

/// Takes `items`' instances, leaving only their placement matrix to blend from, so the instances
/// stay held once and edits update them in place.
fn take_instances(items: &mut EntityItems) -> Option<crate::InstancedItems> {
    let instanced = items.instanced.as_mut()?;
    let rows = crate::InstanceRows::Whole(Arc::default());
    let bare = crate::InstancedItems {
        rows: std::mem::replace(&mut instanced.rows, rows),
        placed: instanced.placed.take(),
        ..instanced.clone()
    };
    Some(bare)
}

/// The render side: the mirror of a [`SceneCache`], assembled into a [`RenderWorld`] on demand.
/// For a playing world it also keeps where the previous tick had what moved, to draw between
/// ticks ([`RenderScene::world_at`]).
#[derive(Debug, Default)]
pub struct RenderScene {
    held: BTreeMap<EntityId, Held>,
    /// What moved in the latest tick, in id order.
    motions: Vec<Motion>,
    /// The entities changed in the latest tick, and how the tick before had them (`None`: they
    /// are new, or aren't drawn between ticks).
    changed: BTreeMap<EntityId, Option<Box<EntityItems>>>,
    world: RenderWorld,
    /// Whether `world` must be assembled again, not just moved.
    stale: bool,
    /// How far between the ticks `world` is drawn.
    shown: Option<f32>,
    /// Simulated seconds of the latest update (material shader graphs' time).
    time: f32,
}

/// One entity's items, and where a move put its draws since they came.
#[derive(Debug)]
struct Held {
    items: Box<EntityItems>,
    at: Option<Transform>,
    /// Where its items are in the assembled world.
    rows: Rows,
}

impl Held {
    fn new(items: Box<EntityItems>) -> Self {
        Self {
            items,
            at: None,
            rows: Rows::default(),
        }
    }

    /// The items with its draws where they are now.
    fn now(&mut self) -> &EntityItems {
        if let Some(at) = self.at {
            self.items.place_draws(at.matrix());
        }
        &self.items
    }

    /// Where its draws are.
    fn place(&self) -> Transform {
        self.at.unwrap_or_else(|| {
            let matrix = self.items.draw.as_ref().map_or(Mat4::IDENTITY, |d| d.world);
            let (scale, rotation, translation) = matrix.to_scale_rotation_translation();
            Transform {
                translation,
                rotation,
                scale,
            }
        })
    }
}

/// One entity's move over the latest tick.
#[derive(Debug, Clone, Copy)]
struct Motion {
    entity: EntityId,
    /// Its first draw in the assembled world.
    row: usize,
    from: Transform,
    to: Transform,
}

impl Motion {
    /// Its matrix `alpha` of the way: scale and translation linearly, rotation spherically.
    fn at(&self, alpha: f32) -> Mat4 {
        if alpha >= 1.0 {
            return self.to.matrix();
        }
        let (a, b) = (&self.from, &self.to);
        let rotation = match a.rotation == b.rotation {
            true => b.rotation,
            false => a.rotation.slerp(b.rotation, alpha),
        };
        Mat4::from_scale_rotation_translation(
            a.scale.lerp(b.scale, alpha),
            rotation,
            a.translation.lerp(b.translation, alpha),
        )
    }

    /// Puts its draws there in `draws`, the assembled world's from row `start` on.
    fn show(&self, draws: &mut [DrawItem], start: usize, alpha: f32) {
        let matrix = self.at(alpha);
        let mine = self.row.checked_sub(start);
        let mine = mine
            .and_then(|row| draws.get_mut(row..))
            .into_iter()
            .flatten();
        mine.take_while(|d| d.entity == self.entity)
            .for_each(|d| d.world = matrix);
    }
}

/// [`Motion::show`] for every one of `motions` (their rows go up).
fn show_all(motions: &[Motion], draws: &mut [DrawItem], alpha: f32) {
    let (mut parts, mut rest, mut start) = (Vec::new(), draws, 0);
    let mut ranges = concordia_core::wide::ranges(motions.len()).peekable();
    while let Some(range) = ranges.next() {
        let next = ranges.peek().map(|r| motions[r.start].row);
        let end = next.map_or(start + rest.len(), |row| row.max(start));
        let (mine, after) = rest.split_at_mut(end - start);
        parts.push((&motions[range], start, mine));
        (rest, start) = (after, end);
    }
    concordia_core::wide::each(&mut parts, motions.len(), |(motions, start, draws)| {
        motions.iter().for_each(|m| m.show(draws, *start, alpha));
    });
}

impl RenderScene {
    /// Sets the simulated seconds the scene's worlds carry.
    pub fn set_time(&mut self, time: f32) {
        self.time = time;
        self.world.time = time;
    }

    /// Applies the delta of a new simulation tick, remembering the changed entities' previous items.
    pub fn apply_tick(&mut self, delta: SceneDelta) {
        self.take(delta, true);
    }

    /// Applies a delta from the engine side.
    pub fn apply(&mut self, delta: SceneDelta) {
        self.take(delta, false);
    }

    /// Applies `delta`; with `remember`, what changed is drawn between its old and new items.
    fn take(&mut self, delta: SceneDelta, remember: bool) {
        match delta {
            SceneDelta::Full(items) => {
                self.changed.clear();
                self.held = items
                    .into_iter()
                    .map(|(id, mut items)| {
                        items.instanced.iter_mut().for_each(|i| i.ensure_placed());
                        (id, Held::new(items))
                    })
                    .collect();
                self.motions.clear();
                self.stale = true;
            }
            SceneDelta::Changes {
                upserts,
                moved,
                removed,
            } => {
                self.settle_changed(&upserts);
                self.move_to(&moved);
                if upserts.is_empty() && removed.is_empty() {
                    return;
                }
                self.shown = None;
                self.stale |= !removed.is_empty() || !upserts.iter().all(|u| self.fits(u));
                if self.stale {
                    // Its hold on placements goes, so edits update them in place.
                    self.world.instanced.clear();
                }
                for id in removed {
                    self.held.remove(&id);
                }
                let changed = upserts.into_iter().map(|(id, items)| {
                    let before = self.hold(id, items);
                    (id, before.filter(|_| remember))
                });
                self.changed = changed.collect();
            }
        }
    }

    /// Holds `id`'s new items; returns its old ones, as they were drawn last.
    fn hold(&mut self, id: EntityId, items: Box<EntityItems>) -> Option<Box<EntityItems>> {
        let Some(held) = self.held.get_mut(&id) else {
            let items = merge_patch(None, items);
            self.held.insert(id, Held::new(items));
            return None;
        };
        held.now();
        let instances = take_instances(&mut held.items);
        held.at = None;
        Some(std::mem::replace(
            &mut held.items,
            merge_patch(instances, items),
        ))
    }

    /// Whether an entity's new items can go where its old ones are.
    fn fits(&self, (id, items): &(EntityId, Box<EntityItems>)) -> bool {
        let takes = items.takes();
        let held = self.held.get(id);
        takes.is_some() && held.is_some_and(|h| h.items.takes() == takes)
    }

    /// Draws what changed last tick as it is now, unless it is among `upserts` (in id order)
    /// again.
    fn settle_changed(&mut self, upserts: &[(EntityId, Box<EntityItems>)]) {
        let settled = self.stale || self.shown == Some(1.0);
        for (id, _) in std::mem::take(&mut self.changed) {
            let again = upserts.binary_search_by_key(&id, |(id, _)| *id).is_ok();
            let Some(held) = self.held.get_mut(&id).filter(|_| !settled && !again) else {
                continue;
            };
            self.stale |= held.items.takes().is_none();
            let rows = held.rows;
            self.world.put(rows, held.now().clone());
        }
    }

    /// Starts the moves of a new tick (in id order).
    fn move_to(&mut self, moved: &[(EntityId, Transform)]) {
        self.settle(moved);
        self.motions.clear();
        self.shown = None;
        let mut held = self.held.iter_mut().peekable();
        for &(entity, to) in moved {
            while held.next_if(|(id, _)| **id < entity).is_some() {}
            let Some((_, held)) = held.next_if(|(id, _)| **id == entity) else {
                continue;
            };
            self.motions.push(Motion {
                entity,
                row: held.rows.draws,
                from: held.place(),
                to,
            });
            held.at = Some(to);
        }
    }

    /// Draws what moved last tick where it ended, unless it is among `moved` again.
    fn settle(&mut self, moved: &[(EntityId, Transform)]) {
        if self.stale || self.shown == Some(1.0) {
            return;
        }
        let mut again = moved.iter().map(|(id, _)| *id).peekable();
        for motion in &self.motions {
            while again.next_if(|id| *id < motion.entity).is_some() {}
            if again.peek() != Some(&motion.entity) {
                motion.show(&mut self.world.draws, 0, 1.0);
            }
        }
    }

    /// The scene `alpha` of the way from the previous tick to the latest (clamped to [0, 1]).
    pub fn world_at(&mut self, alpha: f32) -> &RenderWorld {
        let alpha = match alpha.is_finite() {
            true => alpha.clamp(0.0, 1.0),
            false => 1.0,
        };
        if self.stale {
            self.assemble(alpha);
        }
        if self.shown != Some(alpha) {
            self.show_changed(alpha);
            show_all(&self.motions, &mut self.world.draws, alpha);
            self.shown = Some(alpha);
        }
        &self.world
    }

    /// The current render world: the latest tick's.
    pub fn world(&mut self) -> &RenderWorld {
        self.world_at(1.0)
    }

    /// Draws what changed `alpha` of the way, in place where it can be.
    fn show_changed(&mut self, alpha: f32) {
        for (id, before) in &self.changed {
            let Some(held) = self.held.get_mut(id) else {
                continue;
            };
            if held.items.takes().is_none() {
                return self.assemble(alpha);
            }
            let rows = held.rows;
            let items = between(before.as_deref(), held.now(), alpha);
            self.world.put(rows, items.into_owned());
        }
    }

    /// Joins every entity's items again, the changed ones `alpha` of the way.
    fn assemble(&mut self, alpha: f32) {
        let mut out = Assembly::default();
        for (id, held) in &mut self.held {
            let before = self.changed.get(id).and_then(Option::as_deref);
            held.rows = out.push(&between(before, held.now(), alpha));
        }
        self.world = out.finish();
        self.world.time = self.time;
        self.find_rows();
        self.stale = false;
        self.shown = None;
    }

    /// Finds each entity's draws in the assembled world (both are in id order).
    fn find_rows(&mut self) {
        let draws = &self.world.draws;
        let (mut row, mut motions) = (0, self.motions.iter_mut().peekable());
        for (id, held) in &mut self.held {
            row += draws[row..].iter().take_while(|d| d.entity < *id).count();
            held.rows.draws = row;
            if let Some(motion) = motions.next_if(|m| m.entity == *id) {
                motion.row = row;
            }
        }
    }
}

/// `now`'s items `alpha` of the way from `before`'s, when there are any.
fn between<'a>(
    before: Option<&EntityItems>,
    now: &'a EntityItems,
    alpha: f32,
) -> Cow<'a, EntityItems> {
    match before.filter(|_| alpha < 1.0) {
        Some(before) => Cow::Owned(blend(before, now, alpha)),
        None => Cow::Borrowed(now),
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
            b.pose = Arc::new(pose);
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
