//! `AnimationTree` → an `.animgraph.ron` version 2 graph over its player's clips, and an
//! `Animator` naming it on the node.

use concordia_interchange::{
    IxAnimGraph, IxAnimatorRef, IxComponent, IxId, ReportCategory, Severity,
};

use super::clips::player_clips;
use super::graph::{Builder, Inputs};
use crate::map::registry::NodeMapper;
use crate::map::view::{MappedNode, NodeView};
use crate::map::world::res::Res;
use crate::text::GodotVariant;

/// Maps `AnimationTree`.
pub(crate) struct AnimationTree;

impl NodeMapper for AnimationTree {
    fn name(&self) -> &'static str {
        "animation_tree"
    }

    fn map(&self, node: &NodeView<'_>, out: &mut MappedNode) {
        let c = ReportCategory::Animation;
        let Some(root) = Res::of_node(node, "tree_root") else {
            if node.get("tree_root").is_some() {
                out.reject(
                    c,
                    "tree_root",
                    "tree_root is not a resource the import can read; no graph is written",
                );
            }
            return;
        };
        let player = node
            .node_path("anim_player")
            .and_then(|p| node.at(&p))
            .filter(|p| p.type_name == "AnimationPlayer");
        let clips = match &player {
            Some(p) => {
                let mut scratch = MappedNode::default();
                player_clips(p, &mut scratch).clips
            }
            None => {
                out.note(
                    Severity::NeedsAgent,
                    c,
                    "anim_player",
                    "anim_player",
                    "the tree names no AnimationPlayer in its scene; its clips can't be found",
                );
                Default::default()
            }
        };
        let base = node
            .node_path("advance_expression_base_node")
            .or_else(|| Some(node.path.to_owned()))
            .and_then(|p| node.at(&p));
        let inputs = Inputs {
            tree: node,
            clips: &clips,
            expression_base: base,
        };
        let built = Builder::new(inputs, out).build(&root);
        let (graph, animations) = match built {
            Ok(g) => g,
            Err(why) => {
                out.note(
                    Severity::Blocked,
                    c,
                    "tree_root",
                    "tree_root",
                    format!("the tree can't be written as a graph: {why}"),
                );
                return;
            }
        };
        report_settings(node, out);
        let id = graph_id(node);
        out.animations.extend(
            animations
                .iter()
                .filter_map(|a| clips.values().find(|c| &c.id == a).cloned()),
        );
        out.components.push(IxComponent::Animator(IxAnimatorRef {
            controller: Some(id.clone()),
            skeleton: None,
        }));
        out.anim_graphs.push(IxAnimGraph {
            id,
            name: graph_name(node),
            graph,
            animations,
        });
    }
}

/// `godot:res://<scene>#<node path>`: a tree's parameter defaults are its own, so its graph is.
fn graph_id(node: &NodeView<'_>) -> IxId {
    let scene = node.scene_id().map_or_else(String::new, |s| s.to_string());
    IxId::new(format!("{scene}#{}", node.path))
}

/// `<scene stem>-<node path>`, e.g. `grove-Player-AnimationTree`.
fn graph_name(node: &NodeView<'_>) -> String {
    let scene = node
        .ctx
        .sources
        .first()
        .map(|s| {
            let file = s.relative().rsplit('/').next().unwrap_or("scene");
            file.split('.').next().unwrap_or(file).to_owned()
        })
        .unwrap_or_default();
    super::join(std::iter::once(scene.as_str()).chain(node.path.split('/')))
}

/// `AnimationMixer.AnimationCallbackModeProcess`: physics, and idle (Godot's default).
const CALLBACK_PHYSICS: i64 = 0;
const CALLBACK_IDLE: i64 = 1;

/// Tree settings with no graph equivalent.
fn report_settings(node: &NodeView<'_>, out: &mut MappedNode) {
    if node.get("active") == Some(&GodotVariant::Bool(false)) {
        out.note(
            Severity::NeedsAgent,
            ReportCategory::Animation,
            "active",
            "active",
            "the tree is inactive in the scene; the engine's player plays from the start",
        );
    }
    if node
        .get("callback_mode_process")
        .and_then(GodotVariant::as_int)
        .unwrap_or(CALLBACK_IDLE)
        != CALLBACK_PHYSICS
    {
        out.note(
            Severity::Approximated,
            ReportCategory::Animation,
            "callback_mode_process",
            "callback_mode_process",
            "the engine advances graphs at the fixed step, as Godot's physics callback mode does",
        );
    }
}
