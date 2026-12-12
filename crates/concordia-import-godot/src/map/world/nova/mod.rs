//! A Niagara-style GDScript particle addon's system node → an interchange particle system.
//!
//! The node's script is not translated: its `system` resource lists emitters, each a spawner,
//! spawn and update module stacks and a renderer, all resources recognized by their script's
//! file name. Each emitter becomes one `IxParticles` built from what Sparx's built-ins express;
//! what they don't is reported per property. The addon's behaviour is read from its resource
//! schema (exported properties and their documented effect), not translated.

mod draft;
mod draw;
mod emitter;
mod keys;
mod modules;
mod part;

use concordia_interchange::{IxComponent, IxParticleSystem, ReportCategory, Severity};

use super::res::Res;
use crate::map::mappers::boolean;
use crate::map::registry::NodeMapper;
use crate::map::view::{MappedNode, NodeView};
use part::Part;

const C: ReportCategory = ReportCategory::Effects;

/// Maps the addon's system node (`script:nova_system_node.gd` in the node table).
pub(crate) struct NovaSystem;

impl NodeMapper for NovaSystem {
    fn name(&self) -> &'static str {
        "nova_system"
    }

    fn map(&self, node: &NodeView<'_>, out: &mut MappedNode) {
        let playing = boolean(node, out, C, "autoplay", true);
        let Some(system) = Res::of_node(node, "system") else {
            let why = match node.get("system") {
                Some(_) => "the particle system resource does not load",
                None => "the node names no particle system",
            };
            out.note(Severity::Dropped, C, "system", "nova:system", why);
            return;
        };
        let mut system = Part::new(system, "system".to_owned());
        let emitters: Vec<_> = system
            .list("emitters")
            .into_iter()
            .filter_map(|e| emitter::map(e, out))
            .collect();
        system.finish(
            out,
            "the particle system resource has no such property to map",
        );
        if emitters.is_empty() {
            out.note(
                Severity::Dropped,
                C,
                "system",
                "nova:system",
                "no emitter of the particle system maps, so nothing is drawn",
            );
            return;
        }
        out.components
            .push(IxComponent::ParticleSystem(IxParticleSystem {
                emitters,
                playing,
            }));
    }
}
