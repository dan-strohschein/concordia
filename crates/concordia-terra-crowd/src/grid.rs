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

/// Each cell's share of a list.
type Shares = QuickMap<(i32, i32), Range<u32>>;

/// Every agent and character by cell, in id order within a cell.
#[derive(Debug, Clone, Default)]
pub struct CrowdGrid(Arc<Cells>);

#[derive(Debug, Default)]
struct Cells {
    cell: f32,
    entries: Vec<GridEntry>,
    index: Arc<Index>,
    /// Each cell's share of `by_cell`.
    cells: Shares,
    /// The entries' slots, cell by cell.
    by_cell: Vec<u32>,
}

impl CrowdGrid {
    /// A grid of `entries` (sorted by id here) in cells `cell` meters wide (at least 0.01).
    pub fn new(entries: Vec<GridEntry>, cell: f32) -> Self {
        Self::default().renewed(entries, cell)
    }

    /// [`CrowdGrid::new`], keeping this grid's index when it holds the same entities.
    pub(crate) fn renewed(&self, mut entries: Vec<GridEntry>, cell: f32) -> Self {
        entries.sort_by_key(|e| e.id);
        let cell = if cell.is_finite() {
            cell.max(0.01)
        } else {
            1.0
        };
        let ids = entries.iter().map(|e| e.id);
        let index = match ids.clone().eq(self.entries().iter().map(|e| e.id)) {
            true => self.0.index.clone(),
            false => Arc::new(ids.zip(0..).collect()),
        };
        let (cells, by_cell) = by_cell(&entries, cell);
        Self(Arc::new(Cells {
            cell,
            entries,
            index,
            cells,
            by_cell,
        }))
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
        (z0..=z1)
            .flat_map(move |z| (x0..=x1).map(move |x| (x, z)))
            .filter_map(|key| grid.cells.get(&key))
            .flat_map(|r| &grid.by_cell[r.start as usize..r.end as usize])
            .map(|&slot| &grid.entries[slot as usize])
    }
}

/// The slots of `entries` cell by cell (in order within one), and each cell's share.
fn by_cell(entries: &[GridEntry], cell: f32) -> (Shares, Vec<u32>) {
    let mut numbers: QuickMap<(i32, i32), u32> = QuickMap::default();
    let mut shares: Vec<Range<u32>> = Vec::new();
    let mut of = Vec::with_capacity(entries.len());
    for e in entries {
        let number = *numbers
            .entry(cell_of(e.position, cell))
            .or_insert(shares.len() as u32);
        if number as usize == shares.len() {
            shares.push(0..0);
        }
        shares[number as usize].end += 1;
        of.push(number);
    }
    let mut start = 0;
    for share in &mut shares {
        let count = share.end;
        *share = start..start;
        start += count;
    }
    let mut sorted = vec![0; entries.len()];
    for (slot, number) in of.into_iter().enumerate() {
        let end = &mut shares[number as usize].end;
        sorted[*end as usize] = slot as u32;
        *end += 1;
    }
    let share = |(key, number): ((i32, i32), u32)| (key, shares[number as usize].clone());
    (numbers.into_iter().map(share).collect(), sorted)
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
            vec![entry(3, 0.2), entry(1, 9.0)],
            vec![entry(1, 0.2)],
        ] {
            let (renewed, new) = (
                first.renewed(entries.clone(), 1.0),
                CrowdGrid::new(entries.clone(), 1.0),
            );
            for n in 1..=3 {
                let id = entry(n, 0.0).id;
                assert_eq!(renewed.get(id), new.get(id), "{n}");
            }
            let near = |g: &CrowdGrid| g.around(Vec3::ZERO, 0.9).copied().collect::<Vec<_>>();
            assert_eq!(near(&renewed), near(&new));
            assert_eq!(near(&renewed).len(), 1);
        }
    }
}
