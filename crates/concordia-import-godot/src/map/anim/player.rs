//! `AnimationPlayer` → its libraries' clips (glTF clips stay in their model; resource clips are
//! sampled for `.clip.ron`).

use super::clips::player_clips;
use crate::map::registry::NodeMapper;
use crate::map::view::{MappedNode, NodeView};

/// Maps `AnimationPlayer`'s `libraries`.
pub(crate) struct AnimationPlayer;

impl NodeMapper for AnimationPlayer {
    fn name(&self) -> &'static str {
        "animation_player"
    }

    fn map(&self, node: &NodeView<'_>, out: &mut MappedNode) {
        let found = player_clips(node, out);
        out.assets.extend(found.assets);
        out.animations.extend(found.clips.into_values());
    }
}
