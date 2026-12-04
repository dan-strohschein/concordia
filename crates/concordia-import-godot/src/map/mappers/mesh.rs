//! `MeshInstance3D` → a mesh renderer (or a skinned mesh) drawing a model's mesh.

use concordia_interchange::{
    IxAsset, IxAssetKind, IxComponent, IxId, IxMeshRef, ReportCategory, Severity,
};

use super::int;
use crate::map::registry::NodeMapper;
use crate::map::value::file_id;
use crate::map::view::{MappedNode, NodeView, Resolved};
use crate::text::GodotVariant;

/// `GeometryInstance3D.cast_shadow` values.
const SHADOWS_OFF: i64 = 0;
const SHADOWS_DOUBLE_SIDED: i64 = 2;
const SHADOWS_ONLY: i64 = 3;

/// The model scenes' mesh resources list their parts' sub-paths here.
pub(crate) const SURFACES: &str = "surfaces";

/// Maps `MeshInstance3D`.
pub(crate) struct MeshInstance;

impl NodeMapper for MeshInstance {
    fn name(&self) -> &'static str {
        "mesh_instance"
    }

    fn map(&self, node: &NodeView<'_>, out: &mut MappedNode) {
        let Some(mesh) = mesh(node, out) else {
            return;
        };
        let materials = materials(node, out);
        let cast_shadows = cast_shadows(node, out);
        let component = match node.get("skin") {
            Some(_) => IxComponent::SkinnedMesh {
                mesh,
                materials,
                skeleton: None,
            },
            None => IxComponent::MeshRenderer {
                mesh,
                materials,
                cast_shadows,
            },
        };
        out.components.push(component);
    }
}

/// The mesh of an instanced model, else `None` (rejected unless absent).
fn mesh(node: &NodeView<'_>, out: &mut MappedNode) -> Option<IxMeshRef> {
    let c = ReportCategory::Asset;
    let resolved = node.resource("mesh");
    let (file, resource) = match resolved {
        Some(Resolved::Internal { file, resource }) if node.ctx.models.contains(file) => {
            (file, resource)
        }
        None if node.get("mesh").is_none() => return None,
        other => {
            let what = match other {
                Some(Resolved::External { path, type_name }) => format!("{type_name} {path}"),
                Some(Resolved::Internal { resource, .. }) => resource.type_name.clone(),
                None => "an unresolved reference".to_owned(),
            };
            out.reject(
                c,
                "mesh",
                format!(
                    "{what}: only meshes of instanced glTF and FBX models are mapped; \
                     the node draws nothing"
                ),
            );
            return None;
        }
    };
    let surfaces: Vec<&str> = resource
        .properties
        .iter()
        .find(|p| p.key == SURFACES)
        .and_then(|p| match &p.value {
            GodotVariant::PackedStringArray(s) => Some(s.iter().map(String::as_str).collect()),
            _ => None,
        })
        .unwrap_or_default();
    let Some(first) = surfaces.first() else {
        out.reject(c, "mesh", format!("{} has no surfaces", resource.id));
        return None;
    };
    if surfaces.len() > 1 {
        out.note(
            Severity::Approximated,
            c,
            "mesh",
            "surfaces",
            format!(
                "{} has {} surfaces; a mesh renderer draws one, so only {first} is drawn",
                resource.id,
                surfaces.len()
            ),
        );
    }
    let asset = file_id(file);
    out.assets.push(IxAsset {
        id: asset.clone(),
        path: file.relative().to_owned(),
        kind: IxAssetKind::Model,
        generate_lods: None,
    });
    Some(IxMeshRef {
        asset,
        sub_path: (*first).to_owned(),
    })
}

/// The material ids: `material_override`, else the surface overrides in surface order.
fn materials(node: &NodeView<'_>, out: &mut MappedNode) -> Vec<IxId> {
    if node.get("material_override").is_some() {
        return material(node, out, "material_override")
            .into_iter()
            .collect();
    }
    let mut surfaces: Vec<(usize, &str)> = node
        .properties
        .iter()
        .filter_map(|p| {
            let i = p
                .key
                .strip_prefix("surface_material_override/")?
                .parse()
                .ok()?;
            Some((i, p.key.as_str()))
        })
        .collect();
    surfaces.sort();
    let mut ids = Vec::new();
    for (expected, (i, key)) in surfaces.into_iter().enumerate() {
        if i != expected {
            out.reject(
                ReportCategory::Material,
                key,
                format!("surface {i} is overridden but surface {expected} is not; materials map in order"),
            );
            continue;
        }
        ids.extend(material(node, out, key));
    }
    ids
}

/// The material property `key` names, as an interchange id.
fn material(node: &NodeView<'_>, out: &mut MappedNode, key: &str) -> Option<IxId> {
    match node.resource(key) {
        Some(Resolved::External { path, .. }) => Some(file_id(&path)),
        Some(Resolved::Internal { file, resource }) => {
            Some(IxId::new(format!("{}::{}", file_id(file), resource.id)))
        }
        None => {
            if !matches!(node.get(key), Some(GodotVariant::Nil) | None) {
                out.reject(
                    ReportCategory::Material,
                    key,
                    format!("{key} names no material"),
                );
            }
            None
        }
    }
}

fn cast_shadows(node: &NodeView<'_>, out: &mut MappedNode) -> bool {
    let c = ReportCategory::Component;
    let mode = int(node, out, c, "cast_shadow", 1);
    let note = match mode {
        SHADOWS_DOUBLE_SIDED => Some("double-sided shadows cast as ordinary shadows"),
        SHADOWS_ONLY => Some("a shadows-only mesh is drawn too"),
        _ => None,
    };
    if let Some(message) = note {
        out.note(
            Severity::Approximated,
            c,
            "cast_shadow",
            "cast_shadow",
            message,
        );
    }
    mode != SHADOWS_OFF
}
