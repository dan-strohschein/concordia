//! The distinct kinds among a frame's draws, so what depends only on a draw's mesh and material is
//! asked once per kind and not once per draw (M7 7.7: a crowd's draws share a handful of kinds).

use std::collections::HashMap;
use std::sync::Arc;

use concordia_assets::AssetRef;
use concordia_core::wide;

use crate::{DrawItem, DrawKind};

/// A mesh as a number: it costs nothing to copy among cores, as a counted reference would.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct MeshId(u32);

/// The numbers of the meshes drawn so far.
#[derive(Debug, Default)]
pub(crate) struct MeshIds {
    ids: HashMap<AssetRef, MeshId>,
    meshes: Vec<AssetRef>,
    /// Numbers of forgotten meshes, for new ones.
    free: Vec<MeshId>,
}

impl MeshIds {
    /// `mesh`'s number, the same every time.
    pub(crate) fn of(&mut self, mesh: &AssetRef) -> MeshId {
        if let Some(id) = self.ids.get(mesh) {
            return *id;
        }
        let id = match self.free.pop() {
            Some(id) => {
                self.meshes[id.0 as usize] = mesh.clone();
                id
            }
            None => {
                self.meshes.push(mesh.clone());
                MeshId(self.meshes.len() as u32 - 1)
            }
        };
        self.ids.insert(mesh.clone(), id);
        id
    }

    /// Frees `mesh`'s number for another.
    pub(crate) fn forget(&mut self, mesh: &AssetRef) {
        self.free.extend(self.ids.remove(mesh));
    }

    /// The mesh numbered `id`.
    pub(crate) fn mesh(&self, id: MeshId) -> Option<&AssetRef> {
        self.meshes.get(id.0 as usize)
    }
}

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
        let ranges: Vec<_> = wide::ranges(draws.len()).collect();
        // Each part numbers its own; the parts' kinds are then numbered together.
        let parts = wide::map(&ranges, draws.len(), |range| {
            Part::of(&draws[range.clone()])
        });
        let mut kinds = Vec::new();
        let mut seen: HashMap<*const DrawKind, u32> = HashMap::new();
        let numbers: Vec<Vec<u32>> = parts
            .iter()
            .zip(&ranges)
            .map(|(part, range)| {
                let firsts = part
                    .firsts
                    .iter()
                    .map(|first| &draws[range.start + first].kind);
                let number = firsts.map(|kind| {
                    *seen.entry(Arc::as_ptr(kind)).or_insert_with(|| {
                        kinds.push(kind.clone());
                        (kinds.len() - 1) as u32
                    })
                });
                number.collect()
            })
            .collect();
        let chunk = ranges.first().map_or(1, ExactSizeIterator::len);
        let of = wide::collect(draws.len(), |i| {
            let part = i / chunk;
            numbers[part][parts[part].of[i % chunk] as usize]
        });
        Self { kinds, of }
    }

    /// The kinds, by number.
    pub(crate) fn iter(&self) -> impl Iterator<Item = &DrawKind> {
        self.kinds.iter().map(|k| &**k)
    }

    /// How many there are.
    pub(crate) fn len(&self) -> usize {
        self.kinds.len()
    }

    /// The number of draw `item`'s kind.
    pub(crate) fn number(&self, item: usize) -> usize {
        self.of[item] as usize
    }

    /// The kinds as draws share them.
    pub(crate) fn shared(&self) -> impl Iterator<Item = &Arc<DrawKind>> {
        self.kinds.iter()
    }

    /// `answer` for each kind.
    pub(crate) fn each<'a, T>(&'a self, answer: impl FnMut(&'a DrawKind) -> T) -> PerKind<'a, T> {
        PerKind {
            answers: self.iter().map(answer).collect(),
            of: &self.of,
        }
    }
}

/// The kinds of some of a frame's draws.
struct Part {
    /// The first draw of each.
    firsts: Vec<usize>,
    /// Each draw's.
    of: Vec<u32>,
}

impl Part {
    fn of(draws: &[DrawItem]) -> Self {
        let mut firsts = Vec::new();
        let mut seen: HashMap<*const DrawKind, u32> = HashMap::new();
        let mut last = (std::ptr::null(), 0);
        let of = draws.iter().enumerate().map(|(i, draw)| {
            let kind = Arc::as_ptr(&draw.kind);
            // Neighbours usually share their kind.
            if last.0 != kind {
                let number = *seen.entry(kind).or_insert_with(|| {
                    firsts.push(i);
                    (firsts.len() - 1) as u32
                });
                last = (kind, number);
            }
            last.1
        });
        Self {
            of: of.collect(),
            firsts,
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
    fn a_crowds_kinds_are_numbered_as_a_few_draws_are() {
        let mut draws = cubes(9_000);
        let other = Arc::new((*draws[0].kind).clone());
        for i in [5_000, 8_999] {
            draws[i].kind = other.clone();
        }
        let kinds = Kinds::of(&draws);
        assert_eq!(kinds.len(), 2);
        let others: Vec<usize> = (0..draws.len()).filter(|i| kinds.number(*i) == 1).collect();
        assert_eq!(others, [5_000, 8_999]);
        assert_eq!(Kinds::of(&[]).len(), 0);
    }

    #[test]
    fn a_mesh_keeps_its_number() {
        let [a, b]: [AssetRef; 2] =
            ["builtin:mesh/cube", "builtin:mesh/plane"].map(|m| m.parse().unwrap());
        let mut ids = MeshIds::default();
        let (first, second) = (ids.of(&a), ids.of(&b));
        assert_ne!(first, second);
        assert_eq!((ids.of(&a), ids.of(&b)), (first, second));
        assert_eq!([ids.mesh(first), ids.mesh(second)], [Some(&a), Some(&b)]);
        ids.forget(&a);
        assert_eq!(ids.of(&b), second);
        assert_eq!(ids.of(&a), first, "the free number is used again");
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
