//! Bodies become root entities: the engine simulates them in world space, as Unreal does with
//! its root actors, so a body nested under other nodes is lifted to the root at its world
//! transform. Its own children stay under it; the source parent goes to provenance.

use std::collections::BTreeMap;

use glam::{DAffine3, DQuat, DVec3};

use super::ctx::{Ctx, entry, source};
use super::flatten::FlatNode;
use crate::model::{IxComponent, IxTrs};
use crate::report::{ReportCategory, Severity};

/// Lifts every nested body in `nodes` (one container's, parents first) to the root.
pub(crate) fn hoist_bodies(container: &str, nodes: &mut [FlatNode], ctx: &mut Ctx<'_>) {
    let mut world: BTreeMap<String, DAffine3> = BTreeMap::new();
    for n in nodes.iter_mut() {
        let parent = n.parent.as_ref().and_then(|p| world.get(p).copied());
        let here = parent.unwrap_or(DAffine3::IDENTITY) * affine(&n.node.transform);
        world.insert(n.id.clone(), here);
        let (Some(parent_id), true) = (n.parent.clone(), is_body(n)) else {
            continue;
        };
        if parent.is_some() {
            n.node.transform = trs(&here);
        }
        ctx.report(entry(
            Severity::Approximated,
            ReportCategory::Physics,
            source(container, &n.id, "parent"),
            "hoisted_body",
            format!(
                "the body is under {parent_id} in the source; engine bodies are roots, so it \
                 imports as one at the same world transform and no longer follows {parent_id}"
            ),
        ));
        n.parent = None;
        n.hoisted_from = Some(parent_id);
    }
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
