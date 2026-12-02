//! Component-space bone matrices, recomputed lazily per dirty chain (12.2).
//!
//! A bone's component matrix is its parent's times `Skeleton::joint_matrix` (the same product
//! `Skeleton::model_space` takes), so cached and fresh values agree bit for bit, and a bone whose
//! chain wasn't written keeps the matrix it had.

use concordia_core::math::Mat4;
use concordia_scene::builtin::Transform;

use crate::program::binding::Binding;

/// Each bone's component matrix and whether it is current; scratch space sized once.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PoseCache {
    model: Vec<Mat4>,
    valid: Vec<bool>,
    chain: Vec<usize>,
    pub(crate) saved: Vec<Mat4>,
}

impl PoseCache {
    /// A cache for `bones` bones, all stale.
    pub(crate) fn new(bones: usize) -> Self {
        Self {
            model: vec![Mat4::IDENTITY; bones],
            valid: vec![false; bones],
            chain: Vec::with_capacity(bones),
            saved: Vec::with_capacity(bones),
        }
    }

    /// Marks every bone stale (a new input pose).
    pub(crate) fn invalidate_all(&mut self) {
        self.valid.fill(false);
    }

    /// Marks bone `j` and its subtree stale (its local transform changed).
    pub(crate) fn invalidate(&mut self, binding: &Binding, j: usize) {
        for &k in binding.hierarchy.subtree(j) {
            self.valid[k] = false;
        }
    }

    /// Bone `j`'s component matrix, computing the stale part of its chain from the root down.
    pub(crate) fn model(&mut self, binding: &Binding, bones: &[Transform], j: usize) -> Mat4 {
        if self.valid[j] {
            return self.model[j];
        }
        self.chain.clear();
        let mut at = j;
        loop {
            self.chain.push(at);
            match parent(binding, at) {
                Some(p) if !self.valid[p] => at = p,
                _ => break,
            }
        }
        while let Some(k) = self.chain.pop() {
            let above = parent(binding, k).map_or(Mat4::IDENTITY, |p| self.model[p]);
            let own = binding
                .skeleton
                .joint_matrix(k, &bones[k])
                .unwrap_or(Mat4::IDENTITY);
            self.model[k] = above * own;
            self.valid[k] = true;
        }
        self.model[j]
    }

    /// The matrix bone `j`'s local transform is relative to: its parent's component matrix times
    /// its fixed offset.
    pub(crate) fn parent_frame(
        &mut self,
        binding: &Binding,
        bones: &[Transform],
        j: usize,
    ) -> Mat4 {
        let above = parent(binding, j).map_or(Mat4::IDENTITY, |p| self.model(binding, bones, p));
        above * binding.skeleton.joints()[j].offset
    }
}

fn parent(binding: &Binding, j: usize) -> Option<usize> {
    binding.skeleton.joints()[j].parent
}
