//! The crowd's spatial grid: a snapshot of every crowd agent and every other character at the
//! start of the crowd's step (last tick's state), bucketed into square cells. A resource rebuilt
//! each tick from hashed state, so it isn't hashed. Its data is shared, so the steps that read it
//! clone it cheaply.

use std::ops::Range;
use std::sync::Arc;

use concordia_core::id::EntityId;
use concordia_core::math::Vec3;
use concordia_core::quick_hash::QuickMap;

/// One agent or character in the snapshot.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GridEntry {
    /// The entity.
    pub id: EntityId,
    /// Its feet.
    pub position: Vec3,
    /// Its radius.
    pub radius: f32,
    /// Its height.
    pub height: f32,
    /// Its velocity.
    pub velocity: Vec3,
    /// The velocity it wants.
    pub desired_velocity: Vec3,
    /// It has a body physics moves (a `CharacterController`): surface agents never push it.
    pub solid: bool,
    /// It is a crowd agent.
    pub crowd: bool,
}

/// Where each entity is in a list.
type Index = QuickMap<EntityId, u32>;

/// Ids in the order they were given, each with its slot.
type Order = Vec<(EntityId, u32)>;

/// Every agent and character by cell, in id order within a cell.
#[derive(Debug, Clone, Default)]
pub struct CrowdGrid(Arc<Cells>);

#[derive(Debug, Default)]
struct Cells {
    cell: f32,
    entries: Vec<GridEntry>,
    index: Index,
    given: Order,
    /// Cells wrap round after this many each way (a power of two), so no agent is too far out;
    /// agents that share a cell this way are far apart.
    side: i32,
    /// Where each cell's share of `by_cell` begins, and the last one's end.
    starts: Vec<u32>,
    /// The entries' slots, cell by cell.
    by_cell: Vec<u32>,
    /// Each entry's cell.
    numbers: Vec<u32>,
}

impl CrowdGrid {
    /// A grid of `entries` (sorted by id here) in cells `cell` meters wide (at least 0.01).
    pub fn new(entries: Vec<GridEntry>, cell: f32) -> Self {
        Self::default().renewed(entries, cell)
    }

    /// [`CrowdGrid::new`], keeping this grid's order and index when it was given the same entities
    /// in the same order, and its memory when no one else holds it.
    pub(crate) fn renewed(self, given: Vec<GridEntry>, cell: f32) -> Self {
        let mut cells = Arc::try_unwrap(self.0).unwrap_or_default();
        cells.cell = if cell.is_finite() {
            cell.max(0.01)
        } else {
            1.0
        };
        let same = given.iter().map(|e| e.id);
        if same.eq(cells.given.iter().map(|(id, _)| *id)) {
            for (entry, (_, slot)) in given.into_iter().zip(&cells.given) {
                cells.entries[*slot as usize] = entry;
            }
        } else {
            cells.place(given);
        }
        cells.share();
        Self(Arc::new(cells))
    }

    /// Where `id` is in [`CrowdGrid::entries`].
    pub fn slot(&self, id: EntityId) -> Option<usize> {
        self.0.index.get(&id).map(|&i| i as usize)
    }

    /// The entry of `id`.
    pub fn get(&self, id: EntityId) -> Option<&GridEntry> {
        self.slot(id).map(|i| &self.0.entries[i])
    }

    /// Every entry, by id.
    pub fn entries(&self) -> &[GridEntry] {
        &self.0.entries
    }

    /// Entries whose cell overlaps the square `center ± range` (a superset of those within range).
    pub fn around(&self, center: Vec3, range: f32) -> impl Iterator<Item = &GridEntry> {
        let grid = &*self.0;
        let (x0, z0) = cell_of(center - Vec3::new(range, 0.0, range), grid.cell);
        let (x1, z1) = cell_of(center + Vec3::new(range, 0.0, range), grid.cell);
        // Once round at most, or a cell would come twice.
        let to = |from: i32, to: i32| to.min(from.saturating_add(grid.side - 1));
        (z0..=to(z0, z1))
            .flat_map(move |z| (x0..=to(x0, x1)).map(move |x| (x, z)))
            .flat_map(|key| &grid.by_cell[grid.share_of(key)])
            .map(|&slot| &grid.entries[slot as usize])
    }
}

impl Cells {
    /// Takes `given` in id order, noting where each came from.
    fn place(&mut self, given: Vec<GridEntry>) {
        self.given = given.iter().map(|e| (e.id, 0)).collect();
        self.entries = given;
        self.entries.sort_by_key(|e| e.id);
        self.index = self.entries.iter().map(|e| e.id).zip(0..).collect();
        for (id, slot) in &mut self.given {
            *slot = self.index[id];
        }
    }

    /// Sorts the entries into cells (a counting sort), about two cells an entry.
    fn share(&mut self) {
        let wide = (self.entries.len() as f64 * 2.0).sqrt() as usize;
        self.side = wide.next_power_of_two().max(8) as i32;
        let count = (self.side * self.side) as usize;
        self.starts.clear();
        self.starts.resize(count + 1, 0);
        let (cell, side) = (self.cell, self.side);
        self.numbers.clear();
        let number = |e: &GridEntry| number(cell_of(e.position, cell), side) as u32;
        self.numbers.extend(self.entries.iter().map(number));
        for number in &self.numbers {
            self.starts[*number as usize] += 1;
        }
        let mut end = 0;
        for start in &mut self.starts {
            end += *start;
            *start = end;
        }
        // Backwards, each cell's end becomes its start and its slots stay in order.
        self.by_cell.resize(self.entries.len(), 0);
        for (slot, number) in self.numbers.iter().enumerate().rev() {
            let start = &mut self.starts[*number as usize];
            *start -= 1;
            self.by_cell[*start as usize] = slot as u32;
        }
    }

    /// The share of `by_cell` in cell `key`.
    fn share_of(&self, key: (i32, i32)) -> Range<usize> {
        if self.starts.is_empty() {
            return 0..0;
        }
        let number = number(key, self.side);
        self.starts[number] as usize..self.starts[number + 1] as usize
    }
}

/// A cell's number among `side` × `side` that wrap round (`side` is a power of two).
fn number((x, z): (i32, i32), side: i32) -> usize {
    ((z & (side - 1)) * side + (x & (side - 1))) as usize
}

/// The cell holding `p` sideways.
fn cell_of(p: Vec3, cell: f32) -> (i32, i32) {
    ((p.x / cell).floor() as i32, (p.z / cell).floor() as i32)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(n: u64, x: f32) -> GridEntry {
        GridEntry {
            id: format!("018bcfe5-6800-7000-a424-{n:012x}").parse().unwrap(),
            position: Vec3::new(x, 0.0, 0.0),
            radius: 0.25,
            height: 1.8,
            velocity: Vec3::ZERO,
            desired_velocity: Vec3::ZERO,
            solid: false,
            crowd: true,
        }
    }

    #[test]
    fn a_renewed_grid_matches_a_new_one_whether_or_not_its_members_changed() {
        let first = CrowdGrid::new(vec![entry(2, 0.5), entry(1, 5.0)], 1.0);
        for entries in [
            vec![entry(1, 0.2), entry(2, 9.0)],
            vec![entry(2, 9.0), entry(1, 0.2)],
            vec![entry(3, 0.2), entry(1, 9.0)],
            vec![entry(1, 0.2)],
        ] {
            let (renewed, new) = (
                first.clone().renewed(entries.clone(), 1.0),
                CrowdGrid::new(entries.clone(), 1.0),
            );
            for n in 1..=3 {
                let id = entry(n, 0.0).id;
                assert_eq!(renewed.get(id), new.get(id), "{n}");
            }
            let near = |g: &CrowdGrid| g.around(Vec3::ZERO, 0.9).copied().collect::<Vec<_>>();
            assert_eq!(near(&renewed), near(&new));
            assert_eq!(renewed.entries(), new.entries());
            assert!(renewed.entries().is_sorted_by_key(|e| e.id));
            assert_eq!(near(&renewed).len(), 1);
        }
    }

    #[test]
    fn a_crowd_spread_over_kilometres_is_found_once_each() {
        // Few agents make few cells (8 each way), which wrap round many times over 4 km.
        let entries: Vec<GridEntry> = (1..=20)
            .map(|n| entry(n, n as f32 * 200.0 - 2000.0))
            .collect();
        let grid = CrowdGrid::new(entries.clone(), 1.0);
        for e in &entries {
            let here: Vec<_> = grid
                .around(e.position, 0.9)
                .filter(|o| o.id == e.id)
                .collect();
            assert_eq!(here.len(), 1, "{}", e.position);
        }
        // A range wider than all the cells still lists each once.
        assert_eq!(grid.around(Vec3::ZERO, 5000.0).count(), 20);
        assert_eq!(CrowdGrid::default().around(Vec3::ZERO, 5.0).count(), 0);
    }
}
