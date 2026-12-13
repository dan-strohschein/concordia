//! One tick's world, read once from the source: validated, quantized, packed by the rule table,
//! indexed by owner and (when the relevance rule has a radius) by grid cell. Also the memory of
//! each entity across ticks, which decides dormancy.

use std::collections::{BTreeMap, BTreeSet};

use bytes::Bytes;
use concordia_net_wire::codec;

use super::packet::MAX_ARCHETYPE_BYTES;
use crate::grid::SpatialGrid;
use crate::{
    ConnectionId, NetId, PropertyCondition, ReplicatedEntity, ReplicationError, ReplicationSource,
    RuleTable,
};

/// One entity as captured: quantized values, and the bytes each travels as.
#[derive(Clone, Debug)]
pub(crate) struct Captured {
    pub(crate) entity: ReplicatedEntity,
    /// The travelling bytes of each property (and whether they are bit-packed), parallel to
    /// `entity.properties`.
    pub(crate) wire: Vec<(Bytes, bool)>,
}

/// One tick's world.
pub(crate) struct Frame {
    pub(crate) tick: u64,
    pub(crate) entities: BTreeMap<NetId, Captured>,
    pub(crate) owned: BTreeMap<ConnectionId, Vec<NetId>>,
    pub(crate) grid: Option<SpatialGrid>,
}

impl Frame {
    /// Reads the source once; errors on duplicate net ids, unordered or duplicate property ids,
    /// over-long archetypes, values their rule can't take or rules that differ from the table.
    pub(crate) fn capture(
        source: &dyn ReplicationSource,
        rules: &RuleTable,
        radius: Option<f32>,
    ) -> Result<Self, ReplicationError> {
        let mut entities = BTreeMap::new();
        let mut owned: BTreeMap<ConnectionId, Vec<NetId>> = BTreeMap::new();
        for e in source.entities() {
            let id = e.id;
            let captured = capture_entity(e, rules)?;
            if let Some(owner) = captured.entity.owner {
                owned.entry(owner).or_default().push(id);
            }
            if entities.insert(id, captured).is_some() {
                return Err(ReplicationError::Invalid(format!(
                    "the source listed {id:?} twice"
                )));
            }
        }
        for ids in owned.values_mut() {
            ids.sort_unstable();
        }
        let grid = grid_of(&entities, radius)?;
        Ok(Self {
            tick: source.tick(),
            entities,
            owned,
            grid,
        })
    }

    /// The ids a connection must consider: all of them, or (with a grid) those near the viewer
    /// plus the connection's own and those it already tracks.
    pub(crate) fn considered(
        &self,
        connection: ConnectionId,
        viewer: [f32; 3],
        radius: Option<f32>,
        tracked: impl Iterator<Item = NetId>,
    ) -> BTreeSet<NetId> {
        let (Some(grid), Some(radius)) = (&self.grid, radius) else {
            return self.entities.keys().copied().chain(tracked).collect();
        };
        let mut ids = grid.around(viewer, radius);
        ids.extend(self.owned.get(&connection).into_iter().flatten().copied());
        ids.extend(tracked);
        ids
    }
}

fn capture_entity(
    mut e: ReplicatedEntity,
    rules: &RuleTable,
) -> Result<Captured, ReplicationError> {
    validate_properties(&e)?;
    validate_archetype(&e)?;
    let mut wire = Vec::with_capacity(e.properties.len());
    for p in &mut e.properties {
        if let Some(rule) = rules.get(p.id)
            && rule != p.quantize
        {
            return Err(ReplicationError::Invalid(format!(
                "{:?} of {:?} is quantized as {:?}, but the rule table says {rule:?}",
                p.id, e.id, p.quantize
            )));
        }
        let quantized = codec::round_trip(&p.value, p.quantize)?;
        if quantized.as_slice() != p.value.as_ref() {
            p.value = Bytes::from(quantized);
        }
        wire.push(rules.pack(p.id, &p.value)?);
    }
    Ok(Captured { entity: e, wire })
}

fn validate_properties(e: &ReplicatedEntity) -> Result<(), ReplicationError> {
    let ordered = e.properties.windows(2).all(|w| w[0].id < w[1].id);
    if !ordered {
        return Err(ReplicationError::Invalid(format!(
            "{:?}'s properties are not in strictly ascending PropertyId order",
            e.id
        )));
    }
    Ok(())
}

fn validate_archetype(e: &ReplicatedEntity) -> Result<(), ReplicationError> {
    if e.archetype.len() <= MAX_ARCHETYPE_BYTES {
        return Ok(());
    }
    Err(ReplicationError::Invalid(format!(
        "{:?}'s archetype {:?} is {} bytes, over the {MAX_ARCHETYPE_BYTES}-byte limit",
        e.id,
        e.archetype,
        e.archetype.len()
    )))
}

fn grid_of(
    entities: &BTreeMap<NetId, Captured>,
    radius: Option<f32>,
) -> Result<Option<SpatialGrid>, ReplicationError> {
    let Some(radius) = radius.filter(|r| r.is_finite() && *r > 0.0) else {
        return Ok(None);
    };
    let mut grid = SpatialGrid::new(radius)?;
    for (id, c) in entities {
        grid.insert(*id, c.entity.position);
    }
    Ok(Some(grid))
}

/// What the replicator remembers of one entity between ticks.
#[derive(Clone, Debug, PartialEq)]
struct Seen {
    digest: u64,
    changed_tick: u64,
    position: [f32; 3],
}

/// Every entity's last digest and change tick, shared by all connections: an entity whose state
/// hasn't changed for `after` ticks is dormant (`after` 0 turns dormancy off).
#[derive(Clone, Debug, Default)]
pub(crate) struct Activity {
    after: u32,
    seen: BTreeMap<NetId, Seen>,
    dormant: BTreeSet<NetId>,
}

impl Activity {
    /// Dormancy after `after` unchanged ticks (0: never).
    pub(crate) fn set_after(&mut self, after: u32) {
        self.after = after;
        if after == 0 {
            self.dormant.clear();
        }
    }

    /// The dormancy setting.
    pub(crate) fn after(&self) -> u32 {
        self.after
    }

    /// Records this frame: which entities changed, which are dormant, where each one is.
    pub(crate) fn observe(&mut self, frame: &Frame) {
        let tracking = self.after > 0;
        let mut seen = BTreeMap::new();
        let mut dormant = BTreeSet::new();
        for (id, c) in &frame.entities {
            let digest = if tracking { digest_of(&c.entity) } else { 0 };
            let changed_tick = match self.seen.get(id) {
                Some(s) if s.digest == digest => s.changed_tick,
                _ => frame.tick,
            };
            if tracking && frame.tick.saturating_sub(changed_tick) >= u64::from(self.after) {
                dormant.insert(*id);
            }
            let position = c.entity.position;
            seen.insert(
                *id,
                Seen {
                    digest,
                    changed_tick,
                    position,
                },
            );
        }
        self.seen = seen;
        self.dormant = dormant;
    }

    /// True if `id` was dormant in the last frame.
    pub(crate) fn is_dormant(&self, id: NetId) -> bool {
        self.dormant.contains(&id)
    }

    /// Where `id` was in the last frame, if it existed.
    pub(crate) fn position(&self, id: NetId) -> Option<[f32; 3]> {
        self.seen.get(&id).map(|s| s.position)
    }
}

/// A 64-bit FNV-1a digest of everything replication sends or decides on for an entity.
fn digest_of(e: &ReplicatedEntity) -> u64 {
    let mut h = Fnv::default();
    h.write(&e.owner.map_or(u64::MAX, |c| u64::from(c.0)).to_le_bytes());
    for c in e.position {
        h.write(&c.to_bits().to_le_bytes());
    }
    h.write(&(e.archetype.len() as u64).to_le_bytes());
    h.write(e.archetype.as_bytes());
    for p in &e.properties {
        h.write(&p.id.0.to_le_bytes());
        h.write(&[condition_tag(p.condition)]);
        h.write(&(p.value.len() as u64).to_le_bytes());
        h.write(&p.value);
    }
    h.0
}

fn condition_tag(c: PropertyCondition) -> u8 {
    match c {
        PropertyCondition::All => 0,
        PropertyCondition::OwnerOnly => 1,
        PropertyCondition::SkipOwner => 2,
        PropertyCondition::InitialOnly => 3,
    }
}

struct Fnv(u64);

impl Default for Fnv {
    fn default() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }
}

impl Fnv {
    fn write(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.0 ^= u64::from(*b);
            self.0 = self.0.wrapping_mul(0x0100_0000_01b3);
        }
    }
}
