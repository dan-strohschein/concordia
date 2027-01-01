//! A hierarchy over boxes that move a little each frame (M7 7.0d): refitted while it stays good,
//! built again when it has worn.

use concordia_bvh::Tree;
use concordia_core::math::Vec3;

/// How much costlier to walk a refitted tree may grow than it was when built.
const WEAR: f32 = 1.3;

/// The tree kept from frame to frame, with its cost when built.
#[derive(Debug, Default)]
pub(crate) struct KeptTree(Option<(Tree, f32)>);

impl KeptTree {
    /// The tree over `bounds` (`None` without any).
    pub(crate) fn over(&mut self, bounds: &[(Vec3, Vec3)]) -> Option<&Tree> {
        let kept = self.0.take();
        if bounds.is_empty() {
            return None;
        }
        let kept = kept.and_then(|(mut tree, built)| {
            tree.refit(bounds).ok()?;
            (tree.cost() <= built * WEAR).then_some((tree, built))
        });
        let (tree, _) = self.0.insert(kept.unwrap_or_else(|| {
            let tree = Tree::build(bounds);
            let cost = tree.cost();
            (tree, cost)
        }));
        Some(tree)
    }
}
