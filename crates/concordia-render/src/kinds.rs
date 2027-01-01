//! The distinct kinds among a frame's draws, so what depends only on a draw's mesh and material is
//! asked once per kind and not once per draw (M7 7.7: a crowd's draws share a handful of kinds).

use std::collections::HashMap;
use std::sync::Arc;

use crate::{DrawItem, DrawKind};

/// A draw's mesh as a key: cheap to keep and, between draws of one kind, to compare.
#[derive(Debug, Clone)]
pub(crate) struct MeshKey(Arc<DrawKind>);

impl MeshKey {
    /// `draw`'s mesh.
    pub(crate) fn of(draw: &DrawItem) -> Self {
        Self(draw.kind.clone())
    }

    /// The mesh.
    pub(crate) fn mesh(&self) -> &concordia_assets::AssetRef {
        &self.0.mesh
    }
}

impl Ord for MeshKey {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        match Arc::ptr_eq(&self.0, &other.0) {
            true => std::cmp::Ordering::Equal,
            false => self.mesh().cmp(other.mesh()),
        }
    }
}

impl PartialOrd for MeshKey {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq for MeshKey {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other).is_eq()
    }
}

impl Eq for MeshKey {}

/// A frame's kinds, numbered in the order its draws first name them.
#[derive(Debug, Default)]
pub(crate) struct Kinds {
    kinds: Vec<Arc<DrawKind>>,
    /// Each draw's kind.
    of: Vec<u32>,
}

impl Kinds {
    /// The kinds of `draws`. Equal kinds that aren't one allocation count apart.
    pub(crate) fn of(draws: &[DrawItem]) -> Self {
        let mut out = Self::default();
        out.of.reserve(draws.len());
        let mut seen: HashMap<*const DrawKind, u32> = HashMap::new();
        let mut last: Option<(*const DrawKind, u32)> = None;
        for draw in draws {
            let kind = Arc::as_ptr(&draw.kind);
            let (_, number) = *last.insert(match last {
                Some((same, number)) if same == kind => (same, number),
                _ => {
                    let number = *seen.entry(kind).or_insert_with(|| {
                        out.kinds.push(draw.kind.clone());
                        (out.kinds.len() - 1) as u32
                    });
                    (kind, number)
                }
            });
            out.of.push(number);
        }
        out
    }

    /// The kinds, by number.
    pub(crate) fn iter(&self) -> impl Iterator<Item = &DrawKind> {
        self.kinds.iter().map(|k| &**k)
    }

    /// `answer` for each kind.
    pub(crate) fn each<'a, T>(&'a self, answer: impl FnMut(&'a DrawKind) -> T) -> PerKind<'a, T> {
        PerKind {
            answers: self.iter().map(answer).collect(),
            of: &self.of,
        }
    }
}

/// One answer per kind, read by draw.
#[derive(Debug)]
pub(crate) struct PerKind<'a, T> {
    answers: Vec<T>,
    of: &'a [u32],
}

impl<T> PerKind<'_, T> {
    /// The answers, one per kind.
    pub(crate) fn answers(&self) -> &[T] {
        &self.answers
    }

    /// The answer for draw `item`'s kind, to fill in.
    pub(crate) fn get_mut(&mut self, item: usize) -> &mut T {
        &mut self.answers[self.of[item] as usize]
    }
}

impl<'a, T: Ord> PerKind<'a, T> {
    /// Each kind's place among the answers in order; equal answers share one.
    pub(crate) fn ranked(self) -> PerKind<'a, usize> {
        let mut all: Vec<&T> = self.answers.iter().collect();
        all.sort();
        all.dedup();
        let rank = |a: &T| all.partition_point(|b| *b < a);
        PerKind {
            answers: self.answers.iter().map(rank).collect(),
            of: self.of,
        }
    }
}

impl<T> std::ops::Index<usize> for PerKind<'_, T> {
    type Output = T;

    /// The answer for draw `item`'s kind.
    fn index(&self, item: usize) -> &T {
        &self.answers[self.of[item] as usize]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `n` draws of one kind.
    fn cubes(n: usize) -> Vec<DrawItem> {
        let kind = DrawKind {
            mesh: "builtin:mesh/cube".parse().unwrap(),
            material: "builtin:material/default".parse().unwrap(),
            cast_shadows: true,
            mobility: Default::default(),
            representation: None,
            params: None,
            receives_decals: true,
            lod_bias: 1.0,
            cull: None,
        };
        let entity = concordia_core::id::IdSource::next_id(
            &mut concordia_core::id::DeterministicIdGen::new(1),
        );
        let draw = DrawItem {
            entity: entity.unwrap(),
            world: Default::default(),
            kind: Arc::new(kind),
            skin: None,
            represented_by: None,
            instanced: false,
            sim_lod: None,
            cloth: None,
            instance: None,
        };
        vec![draw; n]
    }

    #[test]
    fn equal_answers_rank_alike_in_order() {
        let mut draws = cubes(3);
        for (draw, bias) in draws.iter_mut().zip([3.0, 1.0, 3.0]) {
            let kind = DrawKind {
                lod_bias: bias,
                ..(*draw.kind).clone()
            };
            draw.kind = Arc::new(kind);
        }
        let kinds = Kinds::of(&draws);
        let ranks = kinds.each(|k| k.lod_bias as u32).ranked();
        assert_eq!([ranks[0], ranks[1], ranks[2]], [1, 0, 1]);
    }

    #[test]
    fn draws_of_one_kind_share_an_answer() {
        let mut draws = cubes(4);
        let other = DrawKind {
            lod_bias: 2.0,
            ..(*draws[0].kind).clone()
        };
        draws[2].kind = Arc::new(other);
        let kinds = Kinds::of(&draws);
        let mut asked = 0;
        let bias = kinds.each(|k| {
            asked += 1;
            k.lod_bias
        });
        let read: Vec<f32> = (0..4).map(|i| bias[i]).collect();
        assert_eq!(read, [1.0, 1.0, 2.0, 1.0]);
        assert_eq!(bias.answers().len(), 2);
        drop(bias);
        assert_eq!(asked, 2);
    }
}
