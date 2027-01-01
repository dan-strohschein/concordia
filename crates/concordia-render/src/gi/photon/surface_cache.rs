//! The surface cache (M9 9.3b, ADR-0202): `concordia-photon`'s cards placed per mesh, an atlas of
//! rectangles per instance's card, and the three atlas textures capture writes (albedo and
//! opacity; octahedral normal, card depth and coverage; emission). Each frame it plans the cards
//! still to capture within its texel budget; the renderer draws them (`capture`).

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::num::{NonZeroU32, NonZeroU64};
use std::sync::Arc;

use concordia_assets::{AssetRef, MeshData};
use concordia_core::id::EntityId;
use concordia_core::math::camera::rh::{proj::directx, view::look_to_mat4};
use concordia_core::math::{Mat4, Vec3};
use concordia_photon::atlas::{Atlas, CaptureRequest, Rect, schedule};
use concordia_photon::cards::{Card, CardSettings, place_cards};
use concordia_rhi::{
    BufferDesc, BufferUsage, Command, CommandList, Device, Format, MemoryLocation, Texture,
    TextureDesc, TextureUsage, transfer,
};

use super::card_tables::LooseCards;
use super::loose::{Held, HitOwner, LooseSet};
use crate::gi::GiLook;
use crate::kinds::Kinds;
use crate::{RenderError, RenderWorld};

/// The first [`MOST_NAMED`] of `entities`.
fn names(entities: &mut dyn Iterator<Item = EntityId>) -> Vec<String> {
    entities.take(MOST_NAMED).map(|e| e.to_string()).collect()
}

/// Entities the GI report names in a list, at most (a crowd's would be thousands).
const MOST_NAMED: usize = 32;

/// A captured card unlit for more frames than this is stale in the GI report.
pub(crate) const STALE_FRAMES: u64 = 8;

/// The atlas's albedo and opacity format.
pub(crate) const ALBEDO: Format = Format::Rgba8Unorm;
/// Normal (octahedral xy), depth across the card (0 at its face) and coverage.
pub(crate) const NORMAL: Format = Format::Rgba16Float;
/// Emission in nits (unexposed).
pub(crate) const EMISSION: Format = Format::Rgba16Float;
/// The cards' lit radiance (M9 9.4a).
pub(crate) const RADIANCE: Format = Format::Rgba16Float;
/// Their indirect irradiance, accumulated over frames (M9 9.4b).
pub(crate) const INDIRECT: Format = Format::Rgba16Float;

/// One of the atlas's textures.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CacheTarget {
    Albedo,
    Normal,
    Emission,
    Radiance,
    Indirect,
}

impl CacheTarget {
    /// The targets capture writes.
    pub(crate) const CAPTURED: [Self; 3] = [Self::Albedo, Self::Normal, Self::Emission];
    pub(crate) const ALL: [Self; 5] = [
        Self::Albedo,
        Self::Normal,
        Self::Emission,
        Self::Radiance,
        Self::Indirect,
    ];

    pub(crate) fn format(self) -> Format {
        match self {
            Self::Albedo => ALBEDO,
            Self::Normal => NORMAL,
            Self::Emission => EMISSION,
            Self::Radiance => RADIANCE,
            Self::Indirect => INDIRECT,
        }
    }

    /// How its texture is made: drawn into by capture, or written by the lighting passes.
    pub(crate) fn usage(self) -> TextureUsage {
        match self {
            Self::Radiance | Self::Indirect => super::card_light::RADIANCE_USAGE,
            _ => super::capture::ATLAS_USAGE,
        }
    }
}

/// A sample's card side in texels: what one entity of a kind gets when the atlas has no room, so
/// the kind's others have a surface to read (`super::loose`).
const SAMPLE_SIDE: u32 = 16;
/// The share of the atlas kept for samples: one in this many texels.
const SAMPLE_SHARE: u64 = 8;

/// How large the cache is and how fast it fills.
#[derive(Debug, Clone, Copy)]
pub(crate) struct SurfaceCacheSettings {
    /// Atlas side in texels (a power of two).
    pub atlas: u32,
    /// Card texels per metre at LOD 0.
    pub texels_per_metre: f32,
    /// Texels captured per frame (the first card is captured even over it).
    pub budget: u64,
    /// The largest card side in texels (the capture targets' size).
    pub max_card: u32,
    /// Card placement.
    pub cards: CardSettings,
}

impl Default for SurfaceCacheSettings {
    fn default() -> Self {
        Self {
            atlas: 1024,
            texels_per_metre: 32.0,
            budget: 64 * 1024,
            max_card: 128,
            cards: CardSettings::default(),
        }
    }
}

/// An instance's card in the atlas.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct CachedCard {
    pub entity: EntityId,
    pub card: Card,
    pub rect: Rect,
    pub captured: bool,
    /// Its texels hold a capture of its look, wherever the instance was then.
    pub held: bool,
    /// Clip → world of its capture (identity until captured).
    pub inv_view_proj: Mat4,
    /// World → clip of its capture.
    pub view_proj: Mat4,
    /// The instance's world matrix at capture.
    pub world: Mat4,
    /// The capture's depth range in metres.
    pub depth_extent: f32,
    /// Frames the lighting passes have lit it.
    pub lit_frames: u32,
    /// Its material when captured (a hash of the reference).
    pub material: u64,
    /// Something it sees changed since it was last lit (it is relit first).
    pub dirty: bool,
    /// The cache frame it was last lit in.
    pub last_lit: u64,
    /// Frames lit since the scene last changed (radiosity's blend restarts on a change, so GI
    /// follows it within a few frames; M9 9.6b).
    pub since_change: u32,
}

impl CachedCard {
    /// `card` of `draw`, given `rect`, not captured yet.
    fn new(draw: &crate::DrawItem, card: Card, rect: Rect) -> Self {
        Self {
            entity: draw.entity,
            card,
            rect,
            captured: false,
            held: false,
            inv_view_proj: Mat4::IDENTITY,
            view_proj: Mat4::IDENTITY,
            world: draw.world,
            depth_extent: 0.0,
            lit_frames: 0,
            material: crate::instance_params::look_hash(draw),
            dirty: true,
            last_lit: 0,
            since_change: 0,
        }
    }

    /// Captures it on draw `item`, placed by `world`: its lighting starts over.
    fn capture(&mut self, world: &Mat4, item: usize) -> CardJob {
        let CardView {
            view_proj,
            view,
            eye,
            depth_extent,
        } = card_view(&self.card, world);
        (self.captured, self.held) = (true, true);
        self.inv_view_proj = view_proj.inverse();
        self.view_proj = view_proj;
        self.world = *world;
        self.depth_extent = depth_extent;
        self.lit_frames = 0;
        self.dirty = true;
        CardJob {
            item,
            rect: self.rect,
            view_proj,
            view,
            eye,
        }
    }
}

/// A card to capture this frame: the draw it belongs to, where it goes, and its view.
#[derive(Debug, Clone, Copy)]
pub(crate) struct CardJob {
    /// The draw's index in the frame's `RenderWorld::draws`.
    pub item: usize,
    pub rect: Rect,
    /// World to clip, looking at the card's face (reverse-Z).
    pub view_proj: Mat4,
    /// World to view.
    pub view: Mat4,
    /// Where the view looks from, in the world.
    pub eye: Vec3,
}

/// The cache.
pub(crate) struct SurfaceCache {
    settings: SurfaceCacheSettings,
    atlas: Atlas,
    /// Albedo, normal, emission, radiance, and the two indirect textures (a pair: one is read
    /// while the other is written; `latest` is the one written last).
    textures: [Texture; 6],
    /// Their bindless indices.
    indices: [u32; 6],
    latest: usize,
    /// Whether the captured textures hold anything yet (their first use discards them).
    written: bool,
    /// Whether the radiance and indirect textures do.
    lit: bool,
    gathered: [bool; 2],
    /// This frame's lighting work, set by the technique.
    lighting: Option<CardWork>,
    /// What tracers read this frame (set with the lighting).
    trace_scene: Option<super::tracer::TraceScene>,
    /// This frame's gathers (diffuse, reflections), set by the technique (M9 9.6a, 9.7a).
    gathers: Vec<super::gather::GatherWork>,
    /// This frame's debug view, set by the technique (M9 9.9b).
    view: Option<super::view::ViewWork>,
    tables: super::card_tables::CardTables,
    cards: BTreeMap<AssetRef, Vec<Card>>,
    /// Each mesh's smallest card's longer side in metres.
    least: BTreeMap<AssetRef, f32>,
    entries: BTreeMap<(EntityId, usize), CachedCard>,
    /// Each material's mean look.
    looks: HashMap<AssetRef, GiLook>,
    /// This frame's draws without lit cards of their own.
    loose: LooseSet,
    /// Whose light a ray query's hit takes, by the instance it hit.
    owners: Vec<HitOwner>,
    captured_last: usize,
    /// Frames lit so far.
    frame: u64,
    /// The scene changed (every card was marked dirty) since the gather last asked.
    changed: bool,
    /// Entities whose cards found no atlas space in the last plan.
    missing: Vec<EntityId>,
    /// What [`SurfaceCache::follow`] saw, for the same frame's [`SurfaceCache::plan`].
    seen: Option<Seen>,
    /// Cards lit by the last table upload.
    lit_last: u32,
}

impl SurfaceCache {
    /// An empty cache with its atlas textures.
    pub(crate) fn new(
        device: &dyn Device,
        settings: SurfaceCacheSettings,
    ) -> Result<Self, RenderError> {
        let bad = |why: &str| {
            Err(RenderError::InvalidSettings(format!(
                "surface cache: {why}"
            )))
        };
        if !(settings.texels_per_metre.is_finite() && settings.texels_per_metre > 0.0) {
            return bad("texels_per_metre must be positive");
        }
        if settings.max_card == 0 || settings.max_card > settings.atlas {
            return bad("max_card must be within the atlas");
        }
        let atlas =
            Atlas::new(settings.atlas).map_err(|e| RenderError::InvalidSettings(e.to_string()))?;
        let side = NonZeroU32::new(settings.atlas).unwrap_or(NonZeroU32::MIN);
        let make = |target: CacheTarget| {
            device.create_texture(&TextureDesc {
                width: side,
                height: side,
                format: target.format(),
                usage: target.usage(),
                label: format!("surface cache {target:?}"),
                ..TextureDesc::default()
            })
        };
        let textures = [
            make(CacheTarget::Albedo)?,
            make(CacheTarget::Normal)?,
            make(CacheTarget::Emission)?,
            make(CacheTarget::Radiance)?,
            make(CacheTarget::Indirect)?,
            make(CacheTarget::Indirect)?,
        ];
        let mut indices = [0; 6];
        for (i, t) in textures.iter().enumerate() {
            indices[i] = device.texture_index(*t)?.0;
        }
        Ok(Self {
            settings,
            atlas,
            textures,
            indices,
            written: false,
            lit: false,
            gathered: [false; 2],
            latest: 0,
            lighting: None,
            trace_scene: None,
            gathers: Vec::new(),
            view: None,
            tables: Default::default(),
            cards: BTreeMap::new(),
            least: BTreeMap::new(),
            entries: BTreeMap::new(),
            looks: HashMap::new(),
            loose: LooseSet::default(),
            owners: Vec::new(),
            captured_last: 0,
            frame: 0,
            changed: false,
            missing: Vec::new(),
            seen: None,
            lit_last: 0,
        })
    }

    /// Whether mesh `reference` has its cards.
    pub(crate) fn holds(&self, reference: &AssetRef) -> bool {
        self.cards.contains_key(reference)
    }

    /// Places mesh `reference`'s cards.
    pub(crate) fn add_mesh(
        &mut self,
        reference: &AssetRef,
        mesh: &MeshData,
    ) -> Result<(), RenderError> {
        let triangles = concordia_sdf::triangles(&mesh.positions, &mesh.indices)
            .map_err(|e| RenderError::InvalidSettings(format!("{reference}: {e}")))?;
        let cards = place_cards(&triangles, &self.settings.cards)
            .map_err(|e| RenderError::InvalidSettings(format!("{reference}: {e}")))?;
        let longer = |c: &Card| {
            let [a, b] = c.facing.tangents();
            (c.max[a] - c.min[a]).max(c.max[b] - c.min[b])
        };
        let least = cards.iter().map(longer).fold(f32::INFINITY, f32::min);
        self.least.insert(reference.clone(), least);
        self.cards.insert(reference.clone(), cards);
        Ok(())
    }

    /// Keeps material `reference`'s mean look.
    pub(crate) fn add_look(&mut self, reference: &AssetRef, look: GiLook) {
        self.looks.insert(reference.clone(), look);
    }

    /// Drops mesh `reference`'s cards (its instances' atlas space is freed once unseen).
    pub(crate) fn forget_mesh(&mut self, reference: &AssetRef) {
        self.cards.remove(reference);
        self.least.remove(reference);
    }

    /// Notes the instances in `world` that went, moved or changed material since they were
    /// captured (every card is relit and the gathers start over); what is drawn. The technique
    /// calls it before it records the frame's lighting and gathers, so they follow a change on
    /// the frame it happens (M9 9.10a1); [`SurfaceCache::plan`] calls it again, finding nothing new.
    pub(crate) fn track(&mut self, world: &RenderWorld, kinds: &Arc<Kinds>) -> Seen {
        let counts = kinds.each(|k| self.cards.get(&k.mesh).map_or(0, Vec::len));
        let with_cards = concordia_core::wide::filter_map(world.draws.len(), |item| {
            let count = counts[item];
            (count > 0).then(|| (world.draws[item].entity, (item, count)))
        });
        let seen = Seen::new(with_cards, Arc::clone(kinds));
        let gone = self.release_unseen(&seen);
        let changed = self.recapture_changed(&seen, world);
        if gone || changed {
            self.mark_dirty_all();
        }
        seen
    }

    /// [`SurfaceCache::track`], and finds the draws without lit cards of their own this frame (to
    /// call once a frame, before the lighting). `traced`: the draws ray queries see, by instance.
    pub(crate) fn follow(&mut self, world: &RenderWorld, kinds: &Arc<Kinds>, traced: &[u32]) {
        let seen = self.track(world, kinds);
        let held = Held {
            meshes: &self.cards,
            cards: &self.entries,
            looks: &self.looks,
            missing: &self.missing,
        };
        self.loose = LooseSet::find(world, &seen, &held);
        self.owners = self.loose.owners(world, traced);
        self.seen = Some(seen);
    }

    /// The draws without lit cards of their own this frame.
    pub(crate) fn loose(&self) -> &LooseSet {
        &self.loose
    }

    /// This frame's cards to capture: every drawn instance's cards get atlas space (freed when
    /// the instance goes); an instance that moved or changed material is captured again (and
    /// every card relit, since what it shades or shadows changed); and those not captured are
    /// scheduled within the budget, largest on screen (seen from `eye`) first.
    pub(crate) fn plan(&mut self, world: &RenderWorld, eye: Vec3) -> Vec<CardJob> {
        // The frame's lighting tracked the same draws.
        let seen = match self.seen.take() {
            Some(seen) => seen,
            None => self.track(world, &Arc::new(Kinds::of(&world.draws))),
        };
        self.missing.clear();
        let mut pending = Vec::new();
        let (roomy, mut short) = self.by_room(world, &seen);
        let full = short.len();
        let mut last = None;
        for (entity, draws) in roomy {
            let room = self.holds_cards(entity) || self.may_seat(world, draws, &mut last);
            let whole = room && self.seat(world, entity, draws, None);
            self.uncaptured(entity, draws, &mut pending);
            if !whole {
                short.push((entity, draws));
            }
        }
        if short.len() > full {
            short.sort_by_key(|(entity, _)| *entity);
        }
        self.seat_samples(world, &seen, short, &mut pending);
        let requests: Vec<CaptureRequest> = pending
            .iter()
            .enumerate()
            .map(|(i, (key, item))| self.request(i, &self.entries[key], &world.draws[*item], eye))
            .collect();
        let picked = schedule(&requests, self.settings.budget);
        self.captured_last = picked.len();
        picked
            .into_iter()
            .map(|i| {
                let (key, item) = pending[i as usize];
                let entry = self.entries.get_mut(&key).expect("seated above");
                entry.capture(&world.draws[item].world, item)
            })
            .collect()
    }

    /// The entities `seen`, in order: those with cards or maybe room for them, and those without.
    fn by_room<'s>(
        &self,
        world: &RenderWorld,
        seen: &'s Seen,
    ) -> (Vec<EntitySeen<'s>>, Vec<EntitySeen<'s>>) {
        let split = seen.parts(|part| {
            let mut last = None;
            Seen::entities(part).partition::<Vec<_>, _>(|(entity, draws)| {
                self.may_seat(world, draws, &mut last) || self.holds_cards(*entity)
            })
        });
        let (mut roomy, mut short) = (Vec::new(), Vec::new());
        for (some, none) in split {
            roomy.extend(some);
            short.extend(none);
        }
        (roomy, short)
    }

    /// Whether `entity` has cards with atlas space.
    fn holds_cards(&self, entity: EntityId) -> bool {
        let mut held = self.entries.range((entity, 0)..=(entity, usize::MAX));
        held.next().is_some()
    }

    /// Gives `entity`'s cards without atlas space some, `side` texels across or by their size;
    /// whether all have it now.
    fn seat(
        &mut self,
        world: &RenderWorld,
        entity: EntityId,
        draws: &[EntityDraw],
        side: Option<u32>,
    ) -> bool {
        let most = draws.iter().map(|(_, (_, n))| *n).max().unwrap_or(0);
        let held = self.entries.range((entity, 0)..=(entity, usize::MAX));
        if held.count() >= most {
            return true;
        }
        let mut whole = true;
        for c in 0..most {
            let Some(item) = Seen::item(draws, c) else {
                continue;
            };
            let (key, draw) = ((entity, c), &world.draws[item]);
            if self.entries.contains_key(&key) {
                continue;
            }
            let card = self.cards[&draw.mesh][c];
            let rect = match side {
                Some(side) => self.atlas.alloc(side, side),
                None => {
                    let [w, h] = self.texels(&card, &draw.world);
                    match self.reserved_from(w.max(h)) {
                        true => None,
                        false => self.atlas.alloc(w, h),
                    }
                }
            };
            match rect {
                Some(rect) => {
                    self.entries.insert(key, CachedCard::new(draw, card, rect));
                }
                None => whole = false,
            }
        }
        whole
    }

    /// Whether the atlas may have room for a card of an entity without any: cheap, for a crowd it
    /// hasn't. `last`: the mesh asked about before, and its smallest card's longer side.
    fn may_seat<'w>(
        &self,
        world: &'w RenderWorld,
        draws: &[EntityDraw],
        last: &mut Option<(&'w AssetRef, f32)>,
    ) -> bool {
        let [(_, (item, _))] = draws else {
            return true;
        };
        let draw = &world.draws[*item];
        // Neighbours usually share their mesh.
        let least = match *last {
            Some((mesh, least)) if std::ptr::eq(mesh, &draw.mesh) => least,
            _ => self.least.get(&draw.mesh).copied().unwrap_or(0.0),
        };
        *last = Some((&draw.mesh, least));
        let side = self.least_texels(least, &draw.world);
        !self.atlas.is_full_for(side) && !self.reserved_from(side)
    }

    /// Whether a card `side` texels across would take space kept for samples.
    fn reserved_from(&self, side: u32) -> bool {
        let all = u64::from(self.settings.atlas).pow(2);
        let side = u64::from(side.next_power_of_two());
        self.atlas.used_texels() + side * side > all - all / SAMPLE_SHARE
    }

    /// Of the entities left `short` of atlas space, gives the first of each kind none has whole
    /// cards of a sample; the others are missing.
    fn seat_samples(
        &mut self,
        world: &RenderWorld,
        seen: &Seen,
        short: Vec<(EntityId, &[EntityDraw])>,
        pending: &mut Vec<(CardKey, usize)>,
    ) {
        if short.is_empty() {
            return;
        }
        let mut whole = self.whole_kinds(world, seen, &short);
        self.missing.reserve(short.len());
        // By the shared kind first: hashing a crowd's looks each frame is slow.
        let mut met = vec![false; seen.kinds.len()];
        for (entity, draws) in short {
            let first = Seen::item(draws, 0).is_some_and(|item| {
                !std::mem::replace(&mut met[seen.kinds.number(item)], true) && {
                    let draw = &world.draws[item];
                    whole.insert((&draw.mesh, crate::instance_params::look_hash(draw)))
                }
            });
            if first && self.seat(world, entity, draws, Some(SAMPLE_SIDE)) {
                pending.retain(|((e, _), _)| *e != entity);
                self.uncaptured(entity, draws, pending);
            } else {
                self.missing.push(entity);
            }
        }
    }

    /// The meshes and looks of the entities with atlas space for all their cards (not `short`).
    fn whole_kinds<'w>(
        &self,
        world: &'w RenderWorld,
        seen: &Seen,
        short: &[(EntityId, &[EntityDraw])],
    ) -> HashSet<(&'w AssetRef, u64)> {
        let mut owners: Vec<EntityId> = self.entries.keys().map(|(e, _)| *e).collect();
        owners.dedup();
        owners
            .into_iter()
            .filter(|e| short.binary_search_by_key(e, |(s, _)| *s).is_err())
            .filter_map(|e| seen.draw_of(e, 0))
            .map(|item| {
                let draw = &world.draws[item];
                (&draw.mesh, crate::instance_params::look_hash(draw))
            })
            .collect()
    }

    /// Adds `entity`'s cards with atlas space and no capture to `pending`, each with its draw.
    fn uncaptured(
        &self,
        entity: EntityId,
        draws: &[EntityDraw],
        pending: &mut Vec<(CardKey, usize)>,
    ) {
        let held = self.entries.range((entity, 0)..=(entity, usize::MAX));
        let waiting = held.filter(|(_, entry)| !entry.captured);
        pending.extend(
            waiting.filter_map(|(key, _)| Seen::item(draws, key.1).map(|item| (*key, item))),
        );
    }

    /// The request to capture `entry` on `draw`, the `i`th.
    fn request(
        &self,
        i: usize,
        entry: &CachedCard,
        draw: &crate::DrawItem,
        eye: Vec3,
    ) -> CaptureRequest {
        let centre = draw
            .world
            .transform_point3((entry.card.min + entry.card.max) / 2.0);
        CaptureRequest {
            card: i as u32,
            texels: u64::from(entry.rect.width) * u64::from(entry.rect.height),
            screen: entry.rect.width.max(entry.rect.height) as f32 / centre.distance(eye).max(0.01),
        }
    }

    /// Frees the cards of instances not drawn this frame; whether any went.
    fn release_unseen(&mut self, seen: &Seen) -> bool {
        let gone: Vec<_> = self
            .entries
            .keys()
            .filter(|(entity, c)| seen.draw_of(*entity, *c).is_none())
            .copied()
            .collect();
        for key in &gone {
            if let Some(entry) = self.entries.remove(key) {
                self.atlas.free(entry.rect);
            }
        }
        !gone.is_empty()
    }

    /// Marks the captured cards of instances that moved or changed material for capture again
    /// (their lighting starts over); whether any did.
    fn recapture_changed(&mut self, seen: &Seen, world: &RenderWorld) -> bool {
        let mut any = false;
        for ((entity, c), entry) in &mut self.entries {
            let Some(item) = seen.draw_of(*entity, *c) else {
                continue;
            };
            let draw = &world.draws[item];
            if !entry.held {
                continue;
            }
            let material = crate::instance_params::look_hash(draw);
            let same_look = entry.material == material;
            any |= entry.captured && !(same_look && entry.world == draw.world);
            entry.captured &= same_look && entry.world == draw.world;
            entry.held = same_look;
            entry.material = material;
        }
        any
    }

    /// Every card is relit before the others' round robin resumes, and radiosity's blend starts
    /// over (a light or an instance changed); [`SurfaceCache::take_changed`] tells the gather.
    pub(crate) fn mark_dirty_all(&mut self) {
        for entry in self.entries.values_mut() {
            entry.dirty = true;
            entry.since_change = 0;
        }
        self.changed = true;
    }

    /// Whether the scene changed since this was last asked.
    pub(crate) fn take_changed(&mut self) -> bool {
        std::mem::replace(&mut self.changed, false)
    }

    /// Frames lit so far.
    pub(crate) fn frame(&self) -> u64 {
        self.frame
    }

    /// What an agent reads of the cache (`render.stats` `gi.photon`).
    pub(crate) fn report(&self) -> crate::gi::PhotonStats {
        let captured: Vec<&CachedCard> = self.entries.values().filter(|c| c.captured).collect();
        let lag = |c: &CachedCard| self.frame.saturating_sub(c.last_lit);
        let mut stale: Vec<EntityId> = captured
            .iter()
            .filter(|c| lag(c) > STALE_FRAMES)
            .map(|c| c.entity)
            .collect();
        stale.dedup();
        let side = u64::from(self.settings.atlas);
        crate::gi::PhotonStats {
            cards: self.entries.len() as u32,
            captured: captured.len() as u32,
            lit: self.lit_last,
            atlas_used: self.atlas.used_texels(),
            atlas_texels: side * side,
            update_lag: captured.iter().map(|c| lag(c)).max().unwrap_or(0),
            missing: names(&mut self.missing.iter().copied()),
            missing_count: self.missing.len() as u32,
            stale_count: stale.len() as u32,
            stale: names(&mut stale.into_iter()),
        }
    }

    /// A number of texels every card is at least across on an instance placed by `world` whose
    /// mesh's smallest card is `least` metres across its longer side.
    fn least_texels(&self, least: f32, world: &Mat4) -> u32 {
        let across = least * axis_scales(world).min_element() * self.settings.texels_per_metre;
        // Whole texels, a hair under for rounding.
        ((across * 0.999).round().max(1.0) as u32).min(self.settings.max_card)
    }

    /// A card's texels across at LOD 0 on an instance placed by `world`, within `max_card`.
    fn texels(&self, card: &Card, world: &Mat4) -> [u32; 2] {
        let scaled = Card {
            min: card.min * axis_scales(world),
            max: card.max * axis_scales(world),
            ..*card
        };
        scaled
            .resolution(self.settings.texels_per_metre, 0)
            .map(|t| t.min(self.settings.max_card))
    }

    /// Cards captured by the last plan.
    pub(crate) fn captured_last_frame(&self) -> usize {
        self.captured_last
    }

    /// Every instance's card, in (entity, card) order.
    pub(crate) fn cards(&self) -> Vec<CachedCard> {
        self.entries.values().copied().collect()
    }

    /// The atlas texture of `target`.
    pub(crate) fn texture(&self, target: CacheTarget) -> Texture {
        self.textures[self.slot(target)]
    }

    /// The atlas side in texels.
    pub(crate) fn side(&self) -> u32 {
        self.settings.atlas
    }

    /// Whether the atlas has been written (else its first use may discard it); marks it written.
    pub(crate) fn take_first_use(&mut self) -> bool {
        !std::mem::replace(&mut self.written, true)
    }

    /// The same for the radiance texture.
    pub(crate) fn take_first_light(&mut self) -> bool {
        !std::mem::replace(&mut self.lit, true)
    }

    /// Where `target`'s texture is (the indirect pair's latest for `Indirect`).
    fn slot(&self, target: CacheTarget) -> usize {
        match target {
            CacheTarget::Indirect => 4 + self.latest,
            t => t as usize,
        }
    }

    /// This frame's indirect pair: the texture to read (the latest) and the one to write, each
    /// with its bindless index and whether this is its first use; the written one becomes the
    /// latest.
    pub(crate) fn swap_indirect(&mut self) -> IndirectPair {
        let (read, write) = (4 + self.latest, 5 - self.latest);
        let pair = IndirectPair {
            read: (
                self.textures[read],
                self.indices[read],
                !self.gathered[read - 4],
            ),
            write: (
                self.textures[write],
                self.indices[write],
                !self.gathered[write - 4],
            ),
        };
        self.gathered[write - 4] = true;
        self.latest = write - 4;
        pair
    }

    /// `target`'s bindless index.
    pub(crate) fn texture_index(&self, target: CacheTarget) -> u32 {
        self.indices[self.slot(target)]
    }

    /// Hands the frame the work lighting the cards (the technique's, from `prepare`).
    pub(crate) fn set_lighting(&mut self, work: Option<CardWork>) {
        self.lighting = work;
    }

    /// This frame's lighting work, taken.
    pub(crate) fn take_lighting(&mut self) -> Option<CardWork> {
        self.lighting.take()
    }

    /// Hands the frame one of the technique's gathers (they run after the cards are lit).
    pub(crate) fn add_gather(&mut self, work: super::gather::GatherWork) {
        self.gathers.push(work);
    }

    /// Hands the frame the technique's debug view (it runs after the gathers).
    pub(crate) fn set_view(&mut self, work: super::view::ViewWork) {
        self.view = Some(work);
    }

    /// This frame's debug view, taken.
    pub(crate) fn take_view(&mut self) -> Option<super::view::ViewWork> {
        self.view.take()
    }

    /// This frame's gathers, taken.
    pub(crate) fn take_gathers(&mut self) -> Vec<super::gather::GatherWork> {
        std::mem::take(&mut self.gathers)
    }

    /// Records what tracers read of the scene this frame.
    pub(crate) fn set_trace_scene(&mut self, scene: super::tracer::TraceScene) {
        self.trace_scene = Some(scene);
    }

    /// What tracers read of the scene (`None` before the first lighting).
    pub(crate) fn trace_scene(&self) -> Option<super::tracer::TraceScene> {
        self.trace_scene
    }

    /// Uploads the captured cards and their instances for this frame's lighting and lookups,
    /// with the cards lit this frame within `budget` texels (dirty ones first, largest on screen
    /// from `eye` first; then the longest unlit), and counts the frame for those.
    pub(crate) fn upload_tables(
        &mut self,
        device: &dyn Device,
        eye: Vec3,
        budget: u64,
    ) -> Result<super::card_tables::TableRefs, RenderError> {
        let captured: Vec<CachedCard> = self.cards().into_iter().filter(|c| c.captured).collect();
        let donors = self.donor_cards(&captured);
        let work = light_schedule(&captured, eye, budget);
        let refs = {
            let loose = LooseCards {
                set: &self.loose,
                donors: &donors,
                textures: [CacheTarget::Albedo, CacheTarget::Emission]
                    .map(|t| self.indices[t as usize]),
                owners: &self.owners,
            };
            self.tables.upload(device, &captured, &loose, &work)?
        };
        self.frame += 1;
        self.lit_last = work.len() as u32;
        let keys: Vec<_> = self
            .entries
            .iter()
            .filter(|(_, e)| e.captured)
            .map(|(k, _)| *k)
            .collect();
        for i in work {
            if let Some(entry) = self.entries.get_mut(&keys[i as usize]) {
                entry.lit_frames = entry.lit_frames.saturating_add(1);
                entry.since_change = entry.since_change.saturating_add(1);
                entry.dirty = false;
                entry.last_lit = self.frame;
            }
        }
        Ok(refs)
    }

    /// The cards the loose draws read, by entity, that `captured` lacks (their instance moved: its
    /// texels still hold its look).
    fn donor_cards(&self, captured: &[CachedCard]) -> Vec<CachedCard> {
        let donors: BTreeSet<EntityId> = self.loose.donors().collect();
        let whole = |entity| {
            let first = captured.partition_point(|c| c.entity < entity);
            let all = self.entries.range((entity, 0)..=(entity, usize::MAX));
            captured[first..]
                .iter()
                .take_while(|c| c.entity == entity)
                .count()
                == all.count()
        };
        let lacking = donors.into_iter().filter(|e| !whole(*e));
        lacking
            .flat_map(|e| self.entries.range((e, 0)..=(e, usize::MAX)))
            .map(|(_, c)| *c)
            .collect()
    }

    /// `target`'s texels in `rect`, row by row, as floats (tests and tools).
    pub(crate) fn read(
        &self,
        device: &dyn Device,
        target: CacheTarget,
        rect: Rect,
    ) -> Result<Vec<[f32; 4]>, RenderError> {
        let side = self.settings.atlas;
        let all = read_rgba(device, self.texture(target), (side, side), target.format())?;
        let mut out = Vec::with_capacity((rect.width * rect.height) as usize);
        for y in rect.y..rect.y + rect.height {
            for x in rect.x..rect.x + rect.width {
                out.push(all[(y * side + x) as usize]);
            }
        }
        Ok(out)
    }
}

/// Every texel of `texture` (`size`, `Rgba8Unorm` or `Rgba16Float`) as floats, row by row (tests
/// and tools).
pub(crate) fn read_rgba(
    device: &dyn Device,
    texture: Texture,
    (w, h): (u32, u32),
    format: Format,
) -> Result<Vec<[f32; 4]>, RenderError> {
    let bpp: u32 = match format {
        Format::Rgba8Unorm => 4,
        _ => 8,
    };
    let bytes = u64::from(w) * u64::from(h) * u64::from(bpp);
    let readback = device.create_buffer(&BufferDesc {
        size: NonZeroU64::new(bytes).unwrap_or(NonZeroU64::MIN),
        usage: BufferUsage::COPY_DST,
        memory: MemoryLocation::Readback,
        label: "texture readback".into(),
    })?;
    let mut list = CommandList::new("texture readback");
    list.push(Command::CopyTextureToBuffer {
        src: texture,
        mip: 0,
        dst: readback,
        offset: 0,
        bytes_per_row: w * bpp,
    });
    let read = transfer::submit_and_wait(device, &list)
        .and_then(|()| device.read_buffer(readback, 0, bytes));
    device.destroy_buffer(readback);
    Ok(read?.chunks(bpp as usize).map(texel).collect())
}

/// An entity's card.
type CardKey = (EntityId, usize);

/// An entity, one of its draws and how many cards that one's mesh has.
pub(crate) type EntityDraw = (EntityId, (usize, usize));

/// An entity and its draws with cards.
type EntitySeen<'s> = (EntityId, &'s [EntityDraw]);

/// The drawn instances with cards this frame, by entity: each draw and how many cards it has.
pub(crate) struct Seen {
    draws: Vec<EntityDraw>,
    /// Every draw's kind.
    kinds: Arc<Kinds>,
}

impl Seen {
    /// From draws in frame order, and the kinds of all the frame's draws.
    fn new(mut draws: Vec<EntityDraw>, kinds: Arc<Kinds>) -> Self {
        if !draws.is_sorted_by_key(|(e, _)| *e) {
            draws.sort_by_key(|(e, _)| *e);
        }
        Self { draws, kinds }
    }

    /// Each entity with its draws.
    pub(crate) fn entities(
        draws: &[EntityDraw],
    ) -> impl Iterator<Item = (EntityId, &[EntityDraw])> {
        draws.chunk_by(|a, b| a.0 == b.0).map(|d| (d[0].0, d))
    }

    /// `f` of parts of the draws, in order; an entity's are in one part.
    pub(crate) fn parts<'s, T: Send>(
        &'s self,
        f: impl Fn(&'s [EntityDraw]) -> T + Sync + Send,
    ) -> Vec<T> {
        let (mut parts, mut rest) = (Vec::new(), &self.draws[..]);
        for range in concordia_core::wide::ranges(self.draws.len()) {
            let taken = self.draws.len() - rest.len();
            let most = &rest[range.end.saturating_sub(taken).min(rest.len())..];
            let Some((last, _)) = rest[..rest.len() - most.len()].last() else {
                continue;
            };
            let same = most.iter().take_while(|(e, _)| e == last).count();
            let (part, after) = rest.split_at(rest.len() - most.len() + same);
            parts.push(part);
            rest = after;
        }
        concordia_core::wide::map(&parts, self.draws.len(), |part| f(part))
    }

    /// Every draw's kind.
    pub(crate) fn kinds(&self) -> &Kinds {
        &self.kinds
    }

    /// Of one entity's `draws`, the one card `c` is captured from: the last that has it.
    pub(crate) fn item(draws: &[EntityDraw], c: usize) -> Option<usize> {
        Self::item_with(draws, c).map(|(item, _)| item)
    }

    /// [`Seen::item`], and how many cards its mesh has.
    pub(crate) fn item_with(draws: &[EntityDraw], c: usize) -> Option<(usize, usize)> {
        let has = draws.iter().rev().find(|(_, (_, n))| *n > c);
        has.map(|(_, with)| *with)
    }

    /// The draw `entity`'s card `c` is captured from.
    fn draw_of(&self, entity: EntityId, c: usize) -> Option<usize> {
        let first = self.draws.partition_point(|(e, _)| *e < entity);
        let draws = &self.draws[first..];
        let n = draws.iter().take_while(|(e, _)| *e == entity).count();
        Self::item(&draws[..n], c)
    }
}

/// The cards (indices into `cards`) lit this frame within `budget` texels: dirty ones first,
/// largest on screen from `eye` first, then the longest unlit (ties by index); the first is lit
/// even over the budget.
fn light_schedule(cards: &[CachedCard], eye: Vec3, budget: u64) -> Vec<u32> {
    let screen = |c: &CachedCard| {
        let centre = c.world.transform_point3((c.card.min + c.card.max) / 2.0);
        c.rect.width.max(c.rect.height) as f32 / centre.distance(eye).max(0.01)
    };
    let mut order: Vec<u32> = (0..cards.len() as u32).collect();
    order.sort_by(|&a, &b| {
        let (x, y) = (&cards[a as usize], &cards[b as usize]);
        y.dirty
            .cmp(&x.dirty)
            .then_with(|| match x.dirty {
                true => screen(y).total_cmp(&screen(x)),
                false => x.last_lit.cmp(&y.last_lit),
            })
            .then(a.cmp(&b))
    });
    let mut spent = 0u64;
    let mut picked = Vec::new();
    for i in order {
        let c = &cards[i as usize];
        let texels = u64::from(c.rect.width) * u64::from(c.rect.height);
        if picked.is_empty() || spent + texels <= budget {
            spent += texels;
            picked.push(i);
        }
    }
    picked
}

/// One RGBA texel as floats: 8-bit unorm (4 bytes) or half floats (8).
fn texel(bytes: &[u8]) -> [f32; 4] {
    match bytes.len() {
        4 => [0, 1, 2, 3].map(|i| f32::from(bytes[i]) / 255.0),
        _ => [0, 1, 2, 3].map(|i| {
            crate::motion::half_to_f32(u16::from_le_bytes([bytes[i * 2], bytes[i * 2 + 1]]))
        }),
    }
}

/// The lengths of `world`'s basis vectors.
fn axis_scales(world: &Mat4) -> Vec3 {
    Vec3::new(
        world.x_axis.truncate().length(),
        world.y_axis.truncate().length(),
        world.z_axis.truncate().length(),
    )
}

/// The view of `card` on an instance placed by `world`: an orthographic projection of the card's
/// box seen from outside its face, looking against its facing, u along its first tangent axis
/// and v along its second; depth spans the box (and a margin either side). World to clip, world
/// to view, and the eye in the world.
pub(crate) fn card_view(card: &Card, world: &Mat4) -> CardView {
    let n = card.normal();
    let [t0, t1] = card.facing.tangents();
    let size = (card.max - card.min).max(Vec3::splat(1e-4));
    let margin = 0.01 * size.max_element() + 1e-3;
    let centre = (card.min + card.max) / 2.0;
    let eye = centre + n * (size[card.facing.axis] / 2.0 + margin);
    let mut up = Vec3::ZERO;
    up[t1] = 1.0;
    let view = look_to_mat4(eye, -n, up);
    let (w, h) = (size[t0] / 2.0, size[t1] / 2.0);
    let far = size[card.facing.axis] + 2.0 * margin;
    let proj = directx::orthographic(-w, w, -h, h, far, 0.0);
    let to_local = world.inverse();
    let view = view * to_local;
    CardView {
        view_proj: proj * view,
        view,
        eye: world.transform_point3(eye),
        depth_extent: far * axis_scales(world)[card.facing.axis],
    }
}

/// A card's capture view: world → clip and → view, the eye, and its depth range in metres.
#[derive(Debug, Clone, Copy)]
pub(crate) struct CardView {
    pub view_proj: Mat4,
    pub view: Mat4,
    pub eye: Vec3,
    pub depth_extent: f32,
}

/// The indirect textures a frame reads and writes: texture, bindless index, first use.
#[derive(Debug, Clone, Copy)]
pub(crate) struct IndirectPair {
    pub read: (Texture, u32, bool),
    pub write: (Texture, u32, bool),
}

/// One frame's lighting of the cards: direct light first (adding last frame's indirect
/// irradiance, writing radiance), then radiosity (reading that radiance at its hits, writing
/// indirect irradiance for the next frame); and whether each pass writes its texture first.
pub(crate) struct CardWork {
    pub radiosity: Option<Vec<Command>>,
    pub light: Vec<Command>,
    /// The lit cards' means for reflections, after the light.
    pub means: Vec<Command>,
    pub first_radiance: bool,
    /// The indirect pair (with radiosity).
    pub indirect: Option<IndirectPair>,
}
