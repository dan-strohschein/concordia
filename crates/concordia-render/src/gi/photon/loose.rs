//! Draws without lit cards of their own (M7 7.0d): the atlas had no room, or they moved
//! this frame. A hit on one reads the captured surface of an identical
//! draw that has cards (the same mesh and look; its own from before it moved), and the light
//! `card_loose.slang` gathers for it each frame: irradiance at its box's six faces. Without an
//! identical draw it has its material's mean look.

use std::collections::{BTreeMap, HashMap};

use concordia_assets::AssetRef;
use concordia_core::id::EntityId;
use concordia_core::math::{Mat4, Vec3};

use super::surface_cache::{CachedCard, EntityDraw, Seen};
use crate::gi::{GiLook, scene::FALLBACK};
use crate::{DrawItem, RenderWorld};
use concordia_photon::cards::Card;

/// A frame's loose draws, by what they are.
#[derive(Debug, Default)]
pub(crate) struct LooseSet {
    pub groups: Vec<Group>,
    /// Each loose draw's group and placement.
    pub members: Vec<(u32, Mat4)>,
    /// Which draw each is.
    pub draws: Vec<u32>,
}

/// Whose light a ray's hit on a drawn instance takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HitOwner {
    /// Loose draw `.0`'s of the set.
    Loose(u32),
    /// The entity's cards'.
    Cards(EntityId),
}

/// Loose draws of one mesh and look.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Group {
    /// The entity whose cards they read, and its placement when those were captured.
    pub donor: Option<(EntityId, Mat4)>,
    /// The mesh's cards' box.
    pub bounds: (Vec3, Vec3),
    /// What they show without a donor.
    pub look: GiLook,
}

/// What the cache holds that [`LooseSet::find`] reads.
pub(crate) struct Held<'a> {
    /// Every mesh's cards.
    pub meshes: &'a BTreeMap<AssetRef, Vec<Card>>,
    /// The cards with atlas space, by entity.
    pub cards: &'a BTreeMap<(EntityId, usize), CachedCard>,
    /// Materials' mean looks.
    pub looks: &'a HashMap<AssetRef, GiLook>,
    /// The entities the last plan had no room for, in order.
    pub missing: &'a [EntityId],
}

impl Held<'_> {
    /// Each entity with cards: how many are captured now, and whether all hold a capture.
    fn owners(&self) -> Vec<Owner> {
        let mut out: Vec<Owner> = Vec::new();
        for c in self.cards.values() {
            match out.last_mut().filter(|o| o.entity == c.entity) {
                Some(o) => {
                    o.cards += 1;
                    o.captured += usize::from(c.captured);
                    o.held &= c.held;
                }
                None => out.push(Owner {
                    entity: c.entity,
                    cards: 1,
                    captured: usize::from(c.captured),
                    held: c.held,
                    placed: c.world,
                }),
            }
        }
        out
    }
}

/// An entity with cards in the atlas.
#[derive(Debug, Clone, Copy)]
struct Owner {
    entity: EntityId,
    cards: usize,
    captured: usize,
    held: bool,
    placed: Mat4,
}

impl Owner {
    /// Whether `draw`'s first captures are only a few frames away: it rests. (Approximate light
    /// until then would linger in what its own light is blended into.)
    fn waits(&self, draw: &DrawItem) -> bool {
        !self.held && self.placed == draw.world
    }
}

impl LooseSet {
    /// The entities whose cards are read.
    pub(crate) fn donors(&self) -> impl Iterator<Item = EntityId> + '_ {
        self.groups.iter().filter_map(|g| Some(g.donor?.0))
    }

    /// The draws of `world` (`seen`, those with cards) that own no complete set of lit cards.
    pub(crate) fn find(world: &RenderWorld, seen: &Seen, held: &Held<'_>) -> Self {
        debug_assert!(held.missing.is_sorted());
        let owners = held.owners();
        let parts = seen.parts(|part| Found::among(world, part, &owners, held.missing));
        let mut all = Found::default();
        for part in parts {
            all.loose.extend(part.loose);
            all.donors.extend(part.donors);
        }
        let mut donors = HashMap::new();
        for (item, donor) in all.donors {
            let draw = &world.draws[item];
            let key = (&draw.mesh, crate::instance_params::look_hash(draw));
            donors.entry(key).or_insert(donor);
        }
        Self::grouped(world, (&all.loose, seen), &donors, held)
    }

    /// Whose light a hit on each of `traced` (draws of `world`) takes.
    pub(crate) fn owners(&self, world: &RenderWorld, traced: &[u32]) -> Vec<HitOwner> {
        let mut loose = vec![None; world.draws.len()];
        for (i, draw) in self.draws.iter().enumerate() {
            loose[*draw as usize] = Some(i as u32);
        }
        concordia_core::wide::collect(traced.len(), |i| {
            let draw = traced[i] as usize;
            let cards = HitOwner::Cards(world.draws[draw].entity);
            loose[draw].map_or(cards, HitOwner::Loose)
        })
    }

    /// The `loose` draws (of those `seen`) by kind, each reading the one of `donors` like it.
    fn grouped(
        world: &RenderWorld,
        (loose, seen): (&[u32], &Seen),
        donors: &HashMap<(&AssetRef, u64), (EntityId, Mat4)>,
        held: &Held<'_>,
    ) -> Self {
        let kinds = seen.kinds();
        let mut groups = Vec::new();
        let mut known: Vec<Option<u32>> = vec![None; kinds.len()];
        for &item in loose {
            known[kinds.number(item as usize)].get_or_insert_with(|| {
                groups.push(Group::of(&world.draws[item as usize], donors, held));
                (groups.len() - 1) as u32
            });
        }
        let members = concordia_core::wide::filter_map(loose.len(), |i| {
            let item = loose[i] as usize;
            Some((known[kinds.number(item)]?, world.draws[item].world))
        });
        Self {
            groups,
            members,
            draws: loose.to_vec(),
        }
    }
}

impl Group {
    /// The group of draws like `draw`.
    fn of(
        draw: &DrawItem,
        donors: &HashMap<(&AssetRef, u64), (EntityId, Mat4)>,
        held: &Held<'_>,
    ) -> Self {
        let look = crate::instance_params::look_hash(draw);
        let cards = held.meshes.get(&draw.mesh).map_or(&[][..], Vec::as_slice);
        Self {
            donor: donors.get(&(&draw.mesh, look)).copied(),
            bounds: cards
                .iter()
                .map(|c| (c.min, c.max))
                .reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))
                .unwrap_or_default(),
            look: held.looks.get(&draw.material).copied().unwrap_or(FALLBACK),
        }
    }
}

/// The loose draws among some entities, and the draws others may read.
#[derive(Debug, Default)]
struct Found {
    loose: Vec<u32>,
    /// Each with the entity whose cards they are, and its placement when they were captured.
    donors: Vec<(usize, (EntityId, Mat4))>,
}

impl Found {
    /// Those of the entities with the draws `part`; `owners` and `missing` (of all entities) are in
    /// entity order too.
    fn among(
        world: &RenderWorld,
        part: &[EntityDraw],
        owners: &[Owner],
        missing: &[EntityId],
    ) -> Self {
        let mut out = Self::default();
        let Some(&(start, _)) = part.first() else {
            return out;
        };
        let from = owners.partition_point(|o| o.entity < start);
        let mut owners = owners[from..].iter().peekable();
        let from = missing.partition_point(|m| *m < start);
        let mut missing = missing[from..].iter().peekable();
        for (entity, draws) in Seen::entities(part) {
            while owners.next_if(|o| o.entity < entity).is_some() {}
            let owner = owners.next_if(|o| o.entity == entity);
            while missing.next_if(|m| **m < entity).is_some() {}
            // Without cards and not missing, it is new: it gets them this frame, or joins the
            // missing.
            if owner.is_none() && missing.peek() != Some(&&entity) {
                continue;
            }
            let Some((item, count)) = Seen::item_with(draws, 0) else {
                continue;
            };
            let main = &world.draws[item];
            if let Some(o) = owner.filter(|o| o.held && o.cards == count) {
                out.donors.push((item, (o.entity, o.placed)));
            }
            if owner.is_none_or(|o| o.captured < count && !o.waits(main)) {
                out.loose.push(item as u32);
            }
            if let [_] = draws {
                continue;
            }
            // An entity has one set of cards; its draws elsewhere (an instanced mesh's) have none.
            let others = draws.iter().map(|(_, (item, _))| *item);
            let elsewhere = others.filter(|i| world.draws[*i].world != main.world);
            out.loose.extend(elsewhere.map(|i| i as u32));
        }
        out
    }
}
