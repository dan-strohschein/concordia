//! What changed in a world, sorted for one reader of it ([`World::changes_for`]).

use concordia_core::id::EntityId;

use crate::World;
use crate::component::Component;
use crate::storage::archetype::Archetype;

/// What a reader takes from each entity beside the one component it can follow by itself.
#[derive(Debug, Clone, Copy)]
pub struct Inputs<'a> {
    /// Stable names of the components it reads: a write to any other is no change to it.
    pub read: &'a [&'a str],
    /// Those of `read` that decide, where present, what the followed component means (a parent's
    /// place, say): a write to it there counts as a whole change.
    pub entangled: &'a [&'a str],
}

/// What changed for one reader since a tick; both lists are in id order.
#[derive(Debug, Clone, PartialEq)]
pub struct ChangesFor<C> {
    /// Entities to read again.
    pub changed: Vec<EntityId>,
    /// Entities of which only `C` may have changed, with its value now.
    pub written: Vec<(EntityId, C)>,
    /// Entities despawned, oldest first.
    pub despawned: Vec<EntityId>,
}

/// How a bulk write since the tick touched one archetype's entities.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Written {
    /// Nothing the reader takes.
    Nothing,
    /// Only the followed component, in this column.
    Followed(usize),
    /// Something else it reads.
    Changed,
}

impl World {
    /// What changed after `tick` for a reader of `inputs` and `C`; `None` if `tick` predates the
    /// despawn history (read everything again). Conservative, as [`World::changes_since`] is: a
    /// write to one entity alone counts as a whole change of it.
    pub fn changes_for<C: Component + Copy>(
        &self,
        tick: u64,
        inputs: Inputs<'_>,
    ) -> Option<ChangesFor<C>> {
        let despawned = self.despawned_since(tick)?;
        let id_of = |name: &&str| self.components.by_name(name);
        let read: Vec<_> = inputs.read.iter().filter_map(id_of).collect();
        let entangled: Vec<_> = inputs.entangled.iter().filter_map(id_of).collect();
        let followed = self.components.by_name(C::type_info().name);
        let sort = |a: &Archetype| {
            let written = |c| a.column_index(c).filter(|&col| a.column_tick(col) > tick);
            if a.changed <= tick {
                Written::Nothing
            } else if read.iter().any(|&c| written(c).is_some()) {
                Written::Changed
            } else {
                match followed.and_then(written) {
                    Some(_) if entangled.iter().any(|&c| a.has(c)) => Written::Changed,
                    Some(col) => Written::Followed(col),
                    None => Written::Nothing,
                }
            }
        };
        let archetypes = &self.archetypes.list;
        let bulk: Vec<Written> = archetypes.iter().map(sort).collect();
        let (mut changed, mut written) = (Vec::new(), Vec::new());
        for (id, at, own) in self.entities.slots() {
            match bulk[at.archetype] {
                _ if own > tick => changed.push(id),
                Written::Changed => changed.push(id),
                Written::Nothing => {}
                Written::Followed(col) => {
                    let column = &*archetypes[at.archetype].table.columns[col];
                    written.push((id, crate::storage::column::typed::<C>(column)[at.row]));
                }
            }
        }
        Some(ChangesFor {
            changed,
            written,
            despawned,
        })
    }
}
