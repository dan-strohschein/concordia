//! Simulated bodies (dynamic and character) become root entities: the engine simulates them in
//! world space, as Unreal detaches simulating components, so one nested under other nodes is
//! lifted to the root at its world transform. Its own children stay under it; the source parent
//! goes to provenance. Static and kinematic bodies (areas too) stay under their parent and follow
//! it, as Unreal's attached components and Godot's bodies under a moving node do (M21 21.95).

use std::collections::BTreeMap;

use glam::{DAffine3, DQuat, DVec3};

use super::ctx::{Ctx, entry, source};
use super::flatten::FlatNode;
use crate::model::{IxBodyKind, IxComponent, IxTrs};
use crate::report::{ReportCategory, Severity};

/// Lifts every nested simulated body in `nodes` (one container's, parents first) to the root.
pub(crate) fn hoist_bodies(container: &str, nodes: &mut [FlatNode], ctx: &mut Ctx<'_>) {
    let root = scene_root(nodes);
    let mut world: BTreeMap<String, DAffine3> = BTreeMap::new();
    for n in nodes.iter_mut() {
        let parent = n.parent.as_ref().and_then(|p| world.get(p).copied());
        let here = parent.unwrap_or(DAffine3::IDENTITY) * affine(&n.node.transform);
        world.insert(n.id.clone(), here);
        let (Some(parent_id), true) = (n.parent.clone(), is_simulated(n)) else {
            continue;
        };
        if parent.is_some() {
            n.node.transform = trs(&here);
        }
        let under_root = root.as_deref() == Some(parent_id.as_str());
        ctx.report(hoist_entry(container, &n.id, &parent_id, under_root));
        n.parent = None;
        n.hoisted_from = Some(parent_id);
    }
}

/// The container's one root when it has exactly one and it isn't a body (a Godot scene's root;
/// an Unreal level's actors are many roots, and a body root moves its children).
fn scene_root(nodes: &[FlatNode]) -> Option<String> {
    let mut roots = nodes.iter().filter(|n| n.parent.is_none());
    match (roots.next(), roots.next()) {
        (Some(only), None) if !is_body(only) => Some(only.id.clone()),
        _ => None,
    }
}

/// The report entry for a body hoisted from under `parent_id`: Info when that is the scene's
/// root (the body is placed with each instance of the scene, as before), else Approximated (it
/// no longer follows its parent).
fn hoist_entry(
    container: &str,
    id: &str,
    parent_id: &str,
    under_root: bool,
) -> crate::report::ReportEntry {
    let (severity, message) = match under_root {
        true => (
            Severity::Info,
            "the body is a child of the scene's root in the source; engine bodies are roots, so \
             it imports as one at the same world transform, owned by the root and placed with \
             each instance of the scene (a script that moves the root later doesn't move it)"
                .to_owned(),
        ),
        false => (
            Severity::Approximated,
            format!(
                "the body is under {parent_id} in the source; engine bodies are roots, so it \
                 imports as one at the same world transform and no longer follows {parent_id}"
            ),
        ),
    };
    entry(
        severity,
        ReportCategory::Physics,
        source(container, id, "parent"),
        "hoisted_body",
        message,
    )
}

/// A dynamic or character body: it moves itself, so it can't follow a parent.
fn is_simulated(n: &FlatNode) -> bool {
    n.node.components.iter().any(|c| {
        matches!(c, IxComponent::RigidBody(b)
            if matches!(b.kind, IxBodyKind::Dynamic | IxBodyKind::Character))
    })
}

fn is_body(n: &FlatNode) -> bool {
    n.node
        .components
        .iter()
        .any(|c| matches!(c, IxComponent::RigidBody(_)))
}

fn affine(t: &IxTrs) -> DAffine3 {
    DAffine3::from_scale_rotation_translation(
        DVec3::from_array(t.scale),
        DQuat::from_array(t.rotation).normalize(),
        DVec3::from_array(t.translation),
    )
}

fn trs(a: &DAffine3) -> IxTrs {
    let (scale, rotation, translation) = a.to_scale_rotation_translation();
    IxTrs {
        translation: translation.to_array(),
        rotation: rotation.normalize().to_array(),
        scale: scale.to_array(),
    }
}
