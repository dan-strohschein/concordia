//! A uniform grid over the XZ plane, bucketing network ids by position (M22 22.2d).
//!
//! Rebuilt from the captured world each tick when the relevance rule has a radius, so each
//! connection checks only the entities in the cells around its viewer.

use std::collections::{BTreeMap, BTreeSet};

use crate::{NetId, ReplicationError};

/// Cells further than this from the centre on either axis are never scanned (bounds the work of
/// one query whatever the radius-to-cell ratio).
const MAX_CELLS_PER_AXIS: i64 = 64;

/// Network ids bucketed into square XZ cells, in id order within a cell.
#[derive(Clone, Debug, PartialEq)]
pub struct SpatialGrid {
    cell: f32,
    cells: BTreeMap<(i32, i32), Vec<NetId>>,
}

impl SpatialGrid {
    /// An empty grid of cells `cell` metres wide; errors unless `cell` is finite and above zero.
    pub fn new(cell: f32) -> Result<Self, ReplicationError> {
        if !cell.is_finite() || cell <= 0.0 {
            return Err(ReplicationError::Invalid(format!(
                "a grid cell of {cell} metres is not a finite number above zero"
            )));
        }
        Ok(Self {
            cell,
            cells: BTreeMap::new(),
        })
    }

    /// The cell width in metres.
    pub fn cell(&self) -> f32 {
        self.cell
    }

    /// Adds `id` at `position`; a non-finite position is skipped (it is never near anything).
    pub fn insert(&mut self, id: NetId, position: [f32; 3]) {
        if !(position[0].is_finite() && position[2].is_finite()) {
            return;
        }
        let key = self.cell_of(position[0], position[2]);
        let bucket = self.cells.entry(key).or_default();
        if let Err(at) = bucket.binary_search(&id) {
            bucket.insert(at, id);
        }
    }

    /// Every id in the cells overlapping the square `center ± range` (a superset of those within
    /// `range`), in ascending id order; empty for a non-finite centre or range.
    pub fn around(&self, center: [f32; 3], range: f32) -> BTreeSet<NetId> {
        let mut out = BTreeSet::new();
        if !(center[0].is_finite() && center[2].is_finite() && range.is_finite()) {
            return out;
        }
        let range = range.max(0.0);
        let (x0, z0) = self.cell_of(center[0] - range, center[2] - range);
        let (x1, z1) = self.cell_of(center[0] + range, center[2] + range);
        if span(x0, x1) > MAX_CELLS_PER_AXIS || span(z0, z1) > MAX_CELLS_PER_AXIS {
            out.extend(self.cells.values().flatten().copied());
            return out;
        }
        for z in z0..=z1 {
            for x in x0..=x1 {
                if let Some(ids) = self.cells.get(&(x, z)) {
                    out.extend(ids.iter().copied());
                }
            }
        }
        out
    }

    fn cell_of(&self, x: f32, z: f32) -> (i32, i32) {
        // `as` saturates, so far-away positions land in the edge cells instead of wrapping.
        (
            (x / self.cell).floor() as i32,
            (z / self.cell).floor() as i32,
        )
    }
}

fn span(a: i32, b: i32) -> i64 {
    i64::from(b) - i64::from(a)
}
