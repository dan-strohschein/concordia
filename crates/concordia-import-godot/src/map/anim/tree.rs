//! `AnimationTree` → an `.animgraph.ron` version 2 graph over its player's clips, and an
//! `Animator` naming it and the skeleton it drives (M21 21.5) on the node.

use concordia_interchange::{
    IxAnimGraph, IxAnimatorRef, IxComponent, IxId, ReportCategory, Severity,
};

use super::clips::{PlayerClips, keys_properties, player_clips};
use super::graph::{Builder, Inputs};
use super::skeleton::{driven_skeleton, skeleton_id};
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
        let player = named_player(node, out);
        let found = match &player {
            Some(p) => {
                // The player's own mapper reports its clips' problems.
                let mut scratch = MappedNode::default();
                player_clips(p, &mut scratch)
            }
            None => PlayerClips::default(),
        };
        let base = node
            .node_path("advance_expression_base_node")
            .or_else(|| Some(node.path.to_owned()))
            .and_then(|p| node.at(&p));
        let inputs = Inputs {
            tree: node,
            clips: &found,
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
                .filter_map(|a| found.clips.values().find(|c| &c.id == a).cloned()),
        );
        let skeleton = driven(node, player.as_ref(), &found, out);
        let mut animator = IxAnimatorRef::new(Some(id.clone()), skeleton);
        // The player's clips by name, so scripts can read them on the graph's entity (21.69).
        animator.clips = found.ids();
        out.components.push(IxComponent::Animator(animator));
        out.anim_graphs.push(IxAnimGraph {
            id,
            name: graph_name(node),
            graph,
            animations,
        });
    }
}

/// The `AnimationPlayer` the tree's `anim_player` names (one inside an instanced model is the
/// player its import made from the model's animations); none is reported, saying why.
fn named_player<'v>(tree: &NodeView<'v>, out: &mut MappedNode) -> Option<NodeView<'v>> {
    let why = match tree.node_path("anim_player") {
        None => {
            "the tree names no AnimationPlayer in its scene; its clips can't be found".to_owned()
        }
        Some(path) => match tree.at(&path) {
            Some(p) if p.type_name == "AnimationPlayer" => return Some(p),
            Some(p) => format!(
                "anim_player names {path}, a {}, not an AnimationPlayer; the tree's clips can't be found",
                p.type_name
            ),
            None => format!(
                "anim_player names {path}, which is not in the scene (an instanced model has an AnimationPlayer only when it has animations); the tree's clips can't be found"
            ),
        },
    };
    out.note(
        Severity::NeedsAgent,
        ReportCategory::Animation,
        "anim_player",
        "anim_player",
        why,
    );
    None
}

/// The skeleton the tree drives: its player's `root_node` and tracks rule when it names one
/// (Godot binds them to the player's), else its own `root_node`; none is reported unless its
/// clips key node properties (the graph then plays on the tree's own entity).
fn driven(
    tree: &NodeView<'_>,
    player: Option<&NodeView<'_>>,
    found: &PlayerClips,
    out: &mut MappedNode,
) -> Option<IxId> {
    let mixer = player.unwrap_or(tree);
    match driven_skeleton(mixer, &found.track_nodes) {
        Ok(path) => Some(skeleton_id(tree, &path)),
        // Clips of property tracks play on the tree's own entity (M21 21.20).
        Err(_) if found.clips.values().any(keys_properties) => None,
        Err(why) => {
            out.note(
                Severity::NeedsAgent,
                ReportCategory::Animation,
                "root_node",
                "root_node",
                format!("the graph plays on no skeleton: {why}"),
            );
            None
        }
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

/// `AnimationMixer.AnimationCallbackModeProcess`: physics, idle (Godot's default) and manual.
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
    let mode = node
        .get("callback_mode_process")
        .and_then(GodotVariant::as_int)
        .unwrap_or(CALLBACK_IDLE);
    // The engine samples graphs on its tick and draws once per tick (ADR-0514).
    let (severity, message) = match mode {
        CALLBACK_PHYSICS => return,
        CALLBACK_IDLE => (
            Severity::Info,
            "Godot steps the tree each drawn frame; the engine draws once per tick, so it steps \
             the graph on the tick",
        ),
        _ => (
            Severity::Approximated,
            "the engine advances graphs every tick; Godot's manual mode waits for advance()",
        ),
    };
    out.note(
        severity,
        ReportCategory::Animation,
        "callback_mode_process",
        "callback_mode_process",
        message,
    );
}
