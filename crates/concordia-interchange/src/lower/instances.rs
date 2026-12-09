//! Instanced meshes to entities (M5 5.12): the engine has no instanced-mesh component (the
//! renderer batches draws of one mesh), so each instance becomes a child entity drawing the mesh
//! at the instance's transform. The node keeps its component (entity lowering maps it to
//! nothing), and the expansion is reported `Approximated`.

use super::ctx::{Ctx, entry, source};
use crate::id::IxId;
use crate::model::{IxComponent, IxDocument, IxNode, IxTrs};
use crate::report::{ReportCategory, Severity};

/// Adds one child node per instance of every instanced mesh in the document's scenes and
/// prefabs, reporting each expansion.
pub(crate) fn expand(doc: &mut IxDocument, ctx: &mut Ctx<'_>) {
    for scene in &mut doc.scenes {
        let container = scene.id.as_str().to_owned();
        expand_nodes(&container, &mut scene.nodes, ctx);
    }
    for prefab in &mut doc.prefabs {
        let container = prefab.id.as_str().to_owned();
        expand_nodes(&container, &mut prefab.nodes, ctx);
    }
}

fn expand_nodes(container: &str, nodes: &mut Vec<IxNode>, ctx: &mut Ctx<'_>) {
    let mut added = Vec::new();
    for node in nodes.iter() {
        for (c, comp) in node.components.iter().enumerate() {
            let IxComponent::InstancedMesh {
                mesh,
                materials,
                instances,
            } = comp
            else {
                continue;
            };
            if instances.is_empty() {
                continue;
            }
            for (k, t) in instances.iter().enumerate() {
                added.push(instance_node(node, k, *t, mesh, materials));
            }
            ctx.report(entry(
                Severity::Approximated,
                ReportCategory::Component,
                source(container, node.id.as_str(), &format!("components[{c}]")),
                "instanced_mesh",
                format!(
                    "{} instances became {} child entities drawing the mesh (the engine batches \
                     equal meshes; it has no instanced-mesh component)",
                    instances.len(),
                    instances.len()
                ),
            ));
        }
    }
    nodes.extend(added);
}

/// The child node drawing instance `k`.
fn instance_node(
    node: &IxNode,
    k: usize,
    transform: IxTrs,
    mesh: &crate::model::IxMeshRef,
    materials: &[IxId],
) -> IxNode {
    IxNode {
        id: IxId::new(format!("{}#instance/{k}", node.id.as_str())),
        name: format!("{}_instance_{k}", node.name),
        parent: Some(node.id.clone()),
        transform,
        active: node.active,
        visible: node.visible,
        tags: Vec::new(),
        layer: node.layer,
        components: vec![IxComponent::MeshRenderer {
            mesh: mesh.clone(),
            materials: materials.to_vec(),
            cast_shadows: true,
        }],
        prefab_instance: None,
        instance_of: Vec::new(),
    }
}
