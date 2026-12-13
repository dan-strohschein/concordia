//! Animation (M5 5.5): `AnimationPlayer` libraries → clips (glTF clips by name, resource clips
//! sampled for `.clip.ron`), `AnimationTree` → an `.animgraph.ron` version 2 graph, and
//! `SkeletonIK3D`/`LookAtModifier3D` → `.rig.ron` units (D10). Godot's conventions that differ
//! from the engine's (ADR-0282) are written explicitly.

mod bone_attachment;
mod clips;
mod curve;
mod expression;
mod graph;
mod material_track;
mod player;
mod property;
mod rig;
pub(crate) mod skeleton;
mod track;
mod tree;

use std::sync::Arc;

use super::registry::NodeMapper;

pub use clips::{RESET, looping_by_name};
pub use curve::mirrored;
pub use expression::{ExpressionOutcome, godot_to_grammar, map_expression};
pub use graph::UNMAPPED_NODES;

/// The animation mappers 5.5 registers.
pub(crate) fn mappers() -> Vec<Arc<dyn NodeMapper>> {
    vec![
        Arc::new(player::AnimationPlayer),
        Arc::new(tree::AnimationTree),
        Arc::new(rig::SkeletonIk),
        Arc::new(rig::LookAt),
        Arc::new(rig::Modifier),
        Arc::new(skeleton::Skeleton3d),
        Arc::new(bone_attachment::BoneAttachment),
    ]
}

/// The graph name of a Godot `AnimationTree` parameter path (`parameters/` dropped, `/` → `-`,
/// other characters outside `[A-Za-z0-9_]` → `_`): `parameters/lean/blend_amount` is
/// `lean-blend_amount`.
pub fn parameter_name(godot_path: &str) -> String {
    let path = godot_path.strip_prefix("parameters/").unwrap_or(godot_path);
    join(path.split('/'))
}

/// A graph name from Godot path segments (empty: `root`).
pub(crate) fn join<'s>(segments: impl IntoIterator<Item = &'s str>) -> String {
    let parts: Vec<String> = segments
        .into_iter()
        .filter(|s| !s.is_empty())
        .map(sanitize)
        .collect();
    match parts.is_empty() {
        true => "root".to_owned(),
        false => parts.join("-"),
    }
}

fn sanitize(segment: &str) -> String {
    segment
        .chars()
        .map(|c| match c.is_ascii_alphanumeric() || c == '_' {
            true => c,
            false => '_',
        })
        .collect()
}

/// What a script's `animation_tree.set(path, value)` becomes on the engine's graph player.
#[derive(Debug, Clone, PartialEq)]
pub enum ParameterAction {
    /// Set a bool parameter.
    Bool(String, bool),
    /// Set a float parameter.
    Float(String, f32),
    /// Set an int parameter.
    Int(String, i32),
    /// Fire a trigger.
    Fire(String),
    /// Nothing: the request is `NONE`.
    None,
}

/// The engine action for setting the tree parameter `godot_path` to `value`: a one-shot's
/// `request` enum fires its trigger (`FIRE` → `<n>-request`, `ABORT` → `<n>-abort`,
/// `FADE_OUT` → `<n>-fade_out`); other values set the parameter of the same name.
pub fn parameter_action(
    godot_path: &str,
    value: &crate::text::GodotVariant,
) -> Option<ParameterAction> {
    use crate::text::GodotVariant as V;
    let name = parameter_name(godot_path);
    if let Some(node) = godot_path.strip_suffix("/request") {
        let node = parameter_name(node);
        return match value {
            V::Int(0) => Some(ParameterAction::None),
            V::Int(1) => Some(ParameterAction::Fire(format!("{node}-request"))),
            V::Int(2) => Some(ParameterAction::Fire(format!("{node}-abort"))),
            V::Int(3) => Some(ParameterAction::Fire(format!("{node}-fade_out"))),
            _ => None,
        };
    }
    match value {
        V::Bool(b) => Some(ParameterAction::Bool(name, *b)),
        V::Float(f) => Some(ParameterAction::Float(name, *f as f32)),
        V::Int(i) => Some(ParameterAction::Int(name, i32::try_from(*i).ok()?)),
        _ => None,
    }
}
