//! `AnimationPlayer` → its libraries' clips (glTF clips stay in their model; resource clips are
//! sampled for `.clip.ron`), and an `Animator` playing the clip it starts with on the skeleton
//! its tracks name (M21 21.5), or on its own node when the clip keys only node properties
//! (M21 21.20).

use concordia_interchange::{IxAnimatorRef, IxComponent, ReportCategory, Severity};

use super::clips::{PlayerClips, keys_properties, player_clips};
use super::skeleton::{driven_skeleton, skeleton_id};
use crate::map::registry::NodeMapper;
use crate::map::value::number;
use crate::map::view::{MappedNode, NodeView};
use crate::text::GodotVariant;

const C: ReportCategory = ReportCategory::Animation;

/// Maps `AnimationPlayer`'s `libraries` and the clip it starts with.
pub(crate) struct AnimationPlayer;

impl NodeMapper for AnimationPlayer {
    fn name(&self) -> &'static str {
        "animation_player"
    }

    fn map(&self, node: &NodeView<'_>, out: &mut MappedNode) {
        let found = player_clips(node, out);
        if let Some(animator) = starting(node, &found, out) {
            out.components.push(IxComponent::Animator(animator));
        }
        out.assets.extend(found.assets);
        out.animations.extend(found.clips.into_values());
    }
}

/// The animator for the clip the player starts with (`autoplay`, else `current_animation`),
/// driving the skeleton the player's tracks name; `None` when nothing plays (reported if it
/// should).
fn starting(
    node: &NodeView<'_>,
    found: &PlayerClips,
    out: &mut MappedNode,
) -> Option<IxAnimatorRef> {
    let (key, name) = ["autoplay", "current_animation"]
        .into_iter()
        .find_map(|k| {
            let name = node.get(k).and_then(GodotVariant::as_str)?;
            (!name.is_empty()).then_some((k, name))
        })?;
    let Some(clip) = found.clips.get(name) else {
        out.note(
            Severity::NeedsAgent,
            C,
            key,
            key,
            format!("{key} names {name:?}, which isn't an imported clip of the player (see its entries); nothing plays"),
        );
        return None;
    };
    let skeleton = match driven_skeleton(node, &found.track_nodes) {
        Ok(path) => Some(skeleton_id(node, &path)),
        // A clip of property tracks plays on the player's own entity (M21 21.20).
        Err(_) if keys_properties(clip) => None,
        Err(why) => {
            out.note(
                Severity::NeedsAgent,
                C,
                "root_node",
                "root_node",
                format!("{name:?} plays on no skeleton: {why}; nothing plays"),
            );
            return None;
        }
    };
    Some(IxAnimatorRef {
        clip: Some(clip.id.clone()),
        speed: speed(node, out),
        ..IxAnimatorRef::new(None, skeleton)
    })
}

/// `speed_scale` (Godot's default 1); a value that isn't finite is reported and plays at 1.
fn speed(node: &NodeView<'_>, out: &mut MappedNode) -> f64 {
    match node.get("speed_scale").and_then(number) {
        None => 1.0,
        Some(s) if s.is_finite() => s,
        Some(s) => {
            out.reject(
                C,
                "speed_scale",
                format!("speed_scale {s} isn't finite; the clip plays at 1"),
            );
            1.0
        }
    }
}
