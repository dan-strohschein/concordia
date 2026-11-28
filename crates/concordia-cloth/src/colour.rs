//! Graph colouring of constraints (M8 8.8b, ADR-0183): no two constraints of one colour move the
//! same vertex, so a colour runs in parallel and still gives Gauss–Seidel's result. Greedy, in
//! constraint order, so the same mesh always gets the same colours.

use crate::ClothError;

/// Which constraint group a batch belongs to, in solve order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ConstraintKind {
    /// Triangle edges.
    Stretch,
    /// The vertices opposite interior edges.
    Bend,
    /// Long-range attachments to anchors.
    Tether,
}

/// One colour of one constraint group: the vertices each of its constraints moves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Batch {
    /// The group.
    pub kind: ConstraintKind,
    /// Per constraint, the vertices it moves.
    pub moved: Vec<Vec<u32>>,
}

/// Colours `constraints` (each the `K` vertices it moves) over `vertex_count` vertices: each gets
/// the lowest colour none of its vertices already has.
pub fn colour<const K: usize>(
    vertex_count: usize,
    constraints: &[[u32; K]],
) -> Result<Vec<u32>, ClothError> {
    if let Some(bad) = constraints
        .iter()
        .flatten()
        .find(|&&v| v as usize >= vertex_count)
    {
        return Err(ClothError::Invalid(format!(
            "a constraint moves vertex {bad} of {vertex_count}"
        )));
    }
    let mut held: Vec<Vec<u32>> = vec![Vec::new(); vertex_count];
    Ok(constraints
        .iter()
        .map(|moved| {
            let free = |c: &u32| moved.iter().all(|&v| !held[v as usize].contains(c));
            let c = (0..).find(free).unwrap_or_default();
            for &v in moved {
                held[v as usize].push(c);
            }
            c
        })
        .collect())
}

/// Constraints sorted by colour (stable), with where each colour starts.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Coloured<T> {
    items: Vec<T>,
    /// One start per colour, then the end.
    starts: Vec<u32>,
}

impl<T> Default for Coloured<T> {
    fn default() -> Self {
        Self {
            items: Vec::new(),
            starts: vec![0],
        }
    }
}

impl<T: Copy> Coloured<T> {
    /// Colours `items` by the vertices `moved` says each one moves.
    pub(crate) fn new<const K: usize>(
        vertex_count: usize,
        items: Vec<T>,
        moved: impl Fn(&T) -> [u32; K],
    ) -> Result<Self, ClothError> {
        let keys: Vec<[u32; K]> = items.iter().map(&moved).collect();
        let colours = colour(vertex_count, &keys)?;
        let count = colours.iter().max().map_or(0, |&c| c as usize + 1);
        let mut order: Vec<usize> = (0..items.len()).collect();
        order.sort_by_key(|&i| colours[i]);
        let mut starts = vec![0u32; count + 1];
        for &c in &colours {
            starts[c as usize + 1] += 1;
        }
        for c in 0..count {
            starts[c + 1] += starts[c];
        }
        Ok(Self {
            items: order.into_iter().map(|i| items[i]).collect(),
            starts,
        })
    }

    /// Every constraint, colour by colour.
    pub(crate) fn items(&self) -> &[T] {
        &self.items
    }

    /// Each colour's `(first, count)`.
    pub(crate) fn ranges(&self) -> impl Iterator<Item = (u32, u32)> + '_ {
        self.starts.windows(2).map(|w| (w[0], w[1] - w[0]))
    }

    /// Each colour's constraints.
    pub(crate) fn colours(&self) -> impl Iterator<Item = &[T]> + '_ {
        self.ranges()
            .map(|(first, count)| &self.items[first as usize..(first + count) as usize])
    }
}
