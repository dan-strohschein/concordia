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

use concordia_interchange::{
    IxComponent, IxEffect, IxParticleSystem, IxParticles, ReportCategory, Severity, SourceRef,
};

use super::res::Res;
use crate::map::mappers::boolean;
use crate::map::registry::NodeMapper;
use crate::map::scene::{SceneExtras, entry};
use crate::map::value::file_id;
use crate::map::view::{MapContext, MappedNode, NodeView};
use part::Part;

/// The script file a system resource carries.
const SYSTEM_SCRIPT: &str = "nova_system.gd";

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
        let Some(emitters) = emitters(system, out) else {
            return;
        };
        out.components
            .push(IxComponent::ParticleSystem(IxParticleSystem {
                emitters,
                playing,
            }));
    }
}

/// The system's emitters; none (reported) when no emitter maps.
fn emitters(system: Res<'_>, out: &mut MappedNode) -> Option<Vec<IxParticles>> {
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
        return None;
    }
    Some(emitters)
}

/// Every system resource file of the project as an effect addressed by its path (M21 21.47;
/// Niagara's System asset), so scripts play it by that path; what doesn't map is reported.
pub(crate) fn resources(ctx: &MapContext<'_>, extras: &mut SceneExtras) {
    for path in ctx.resources.keys() {
        let Some(system) = Res::of_file(ctx, path) else {
            continue;
        };
        if system.script_file().as_deref() != Some(SYSTEM_SCRIPT) {
            continue;
        }
        let mut out = MappedNode::default();
        let mapped = emitters(system, &mut out);
        let id = file_id(path);
        for note in out.notes {
            let at = SourceRef {
                file: path.to_string(),
                object: String::new(),
                property_path: note.property,
            };
            extras.entries.push(entry(
                note.severity,
                note.category,
                at,
                &note.feature,
                note.message,
            ));
        }
        // The meshes and model files the emitters' mesh renderers draw.
        extras.assets.append(&mut out.assets);
        extras.meshes.append(&mut out.meshes);
        extras.sprite_textures.append(&mut out.sprite_textures);
        if let Some(emitters) = mapped {
            let name = super::theme::stem(path);
            extras.effects.push(IxEffect {
                id,
                name,
                system: IxParticleSystem {
                    emitters,
                    playing: true,
                },
            });
        }
    }
}
