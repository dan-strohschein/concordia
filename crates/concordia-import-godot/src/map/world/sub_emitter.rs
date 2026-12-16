//! Godot's sub-emitters (M21 21.56): a `GPUParticles3D` whose process material sets
//! `sub_emitter_mode` spawns its `sub_emitter` node's particles at its own. Both become one
//! particle system: the sub-emitter an emitter spawning at the parent's live particles, deaths or
//! collisions (Niagara's location, death and collision event handlers), and the sub-emitter node
//! itself draws nothing of its own.

use concordia_interchange::{IxParticles, IxSpawn, IxSpawnEvent, ReportCategory, Severity};

use super::res::Res;
use crate::map::value::number;
use crate::map::view::{MappedNode, NodeView};

const C: ReportCategory = ReportCategory::Effects;

/// The process material's sub-emitter parameters, read when a sub-emitter merges.
pub(super) const SUB_EMITTER_KEYS: [&str; 6] = [
    "sub_emitter_mode",
    "sub_emitter_frequency",
    "sub_emitter_amount_at_end",
    "sub_emitter_amount_at_collision",
    "sub_emitter_amount_at_start",
    "sub_emitter_keep_velocity",
];

/// Godot's `ParticleProcessMaterial.SubEmitterMode`.
const CONSTANT: i64 = 1;
const AT_END: i64 = 2;
const AT_COLLISION: i64 = 3;
const AT_START: i64 = 4;

/// Particles a Sparx emitter may spawn per source particle per step.
const MOST_PER_SOURCE: i64 = 64;

/// A parent's link to its sub-emitter: the sub-emitter's scene path, the event and the count.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Link {
    /// The sub-emitter node's scene path.
    pub child: String,
    /// Which parent particles it spawns at.
    pub on: IxSpawnEvent,
    /// Particles per parent particle (and step, for `Location`).
    pub count: u32,
}

/// The sub-emitter `node` (a `GPUParticles3D`) spawns into, when its mode maps and its
/// `sub_emitter` names another `GPUParticles3D` with a `ParticleProcessMaterial`.
pub(super) fn link(node: &NodeView<'_>) -> Option<Link> {
    if !node.ctx.is_a(node.type_name, "GPUParticles3D") {
        return None;
    }
    let material = process_material(node)?;
    let (on, amount) = match material.int("sub_emitter_mode", 0) {
        CONSTANT => (IxSpawnEvent::Location, 1),
        AT_END => (
            IxSpawnEvent::Death,
            material.int("sub_emitter_amount_at_end", 1),
        ),
        AT_COLLISION => (
            IxSpawnEvent::Collision,
            material.int("sub_emitter_amount_at_collision", 1),
        ),
        _ => return None,
    };
    let child = node.node_path("sub_emitter")?;
    let target = node.at(&child).filter(|c| c.path != node.path)?;
    process_material(&target)?;
    if !node.ctx.is_a(target.type_name, "GPUParticles3D") {
        return None;
    }
    let count = amount.clamp(1, MOST_PER_SOURCE) as u32;
    Some(Link { child, on, count })
}

/// The `GPUParticles3D` whose sub-emitter `node` is, if any (its scene path).
pub(super) fn parent_of(node: &NodeView<'_>) -> Option<String> {
    node.scene.iter().find_map(|n| {
        let view = node.at(&n.path)?;
        link(&view)
            .filter(|l| l.child == node.path)
            .map(|_| n.path.clone())
    })
}

/// `parent` (named after its node) and its sub-emitter `child` as one system's emitters: the
/// child spawns at the parent's particles by `link`; what Sparx can't follow is reported.
pub(super) fn merge(
    node: &NodeView<'_>,
    link: &Link,
    mut parent: IxParticles,
    mut child: IxParticles,
    out: &mut MappedNode,
) -> Vec<IxParticles> {
    parent.name = leaf(node.path).to_owned();
    child.name = match leaf(&link.child) {
        name if name == parent.name => format!("{name}_sub"),
        name => name.to_owned(),
    };
    child.spawn = Some(IxSpawn::FromEmitter {
        emitter: parent.name.clone(),
        count: link.count,
        on: link.on,
    });
    report(node, link, out);
    vec![parent, child]
}

/// Notes on what the merge approximates or drops.
fn report(node: &NodeView<'_>, link: &Link, out: &mut MappedNode) {
    let Some(material) = process_material(node) else {
        return;
    };
    if link.on == IxSpawnEvent::Location {
        let hz = material
            .get("sub_emitter_frequency")
            .and_then(number)
            .unwrap_or(4.0);
        out.note(
            Severity::Approximated,
            C,
            "process_material/sub_emitter_frequency",
            "process_material/sub_emitter_frequency",
            format!(
                "the sub-emitter spawns one particle per parent particle each step (Sparx \
                 location events), not {hz} per second"
            ),
        );
    }
    if material.boolean("sub_emitter_keep_velocity", false) {
        out.note(
            Severity::Approximated,
            C,
            "process_material/sub_emitter_keep_velocity",
            "process_material/sub_emitter_keep_velocity",
            "sub-emitted particles start with their own spawn velocity, not their parent's",
        );
    }
}

/// Notes for a mode that doesn't map (`AT_START`, or no usable `sub_emitter` node).
pub(super) fn report_unmapped(node: &NodeView<'_>, out: &mut MappedNode) {
    let Some(material) = process_material(node) else {
        return;
    };
    let why = match material.int("sub_emitter_mode", 0) {
        0 => return,
        AT_START => "Sparx has no spawn events: an emitter spawns at another's live particles, \
                     deaths or collisions"
            .to_owned(),
        _ => "the sub-emitter needs `sub_emitter` to name another GPUParticles3D with a \
              ParticleProcessMaterial"
            .to_owned(),
    };
    out.note(
        Severity::Dropped,
        C,
        "process_material/sub_emitter_mode",
        "process_material/sub_emitter_mode",
        why,
    );
}

fn process_material<'a>(node: &NodeView<'a>) -> Option<Res<'a>> {
    Res::of_node(node, "process_material").filter(|m| m.type_name == "ParticleProcessMaterial")
}

/// The last segment of a scene path.
fn leaf(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}
