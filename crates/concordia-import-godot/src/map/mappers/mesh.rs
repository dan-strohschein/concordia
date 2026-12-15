//! `MeshInstance3D` → a mesh renderer (or a skinned mesh) drawing a model's mesh, an `ArrayMesh`
//! or a primitive mesh (`mesh_data`), skinned as `skin` says.

use concordia_assets::MaterialParams;
use concordia_interchange::{
    IxAssetKind, IxComponent, IxId, IxMesh, IxMeshGeometry, IxMeshRef, ReportCategory, Severity,
};

use super::int;
use super::mesh_data::data_mesh;
use super::skin::{Drawn as SkinDrawn, skinning};
use crate::document::SubResource;
use crate::map::instance_uniform::{self, InstanceUniform};
use crate::map::material::material_instance_uniforms;
use crate::map::registry::NodeMapper;
use crate::map::value::{file_asset, file_id};
use crate::map::view::{MapContext, MappedNode, NodeView, Resolved};
use crate::map::world::res::Res;
use crate::res_path::ResPath;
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
        let Some(drawn) = mesh(node, out) else {
            meshless_override(node, out);
            return;
        };
        let materials = drawn_materials(node, &drawn, out);
        let mesh = drawn.mesh;
        let cast_shadows = cast_shadows(node, out);
        let params = instance_params(node, &materials, out);
        let component = match skinning(node, drawn.kind, out) {
            Some(s) => IxComponent::SkinnedMesh {
                mesh,
                materials,
                skeleton: s.skeleton,
                skin: s.skin,
                binds: s.binds,
            },
            None => IxComponent::MeshRenderer {
                mesh,
                materials,
                cast_shadows,
            },
        };
        out.components.push(component);
        out.components
            .extend(params.map(IxComponent::MaterialParams));
        if node.get("material_overlay").is_some() {
            let overlay = material(node, out, "material_overlay");
            out.components
                .extend(overlay.map(|material| IxComponent::MaterialOverlay { material }));
        }
    }
}

/// A mesh-less node's `material_override` (M21 21.49; Unreal's mesh component keeps its
/// `OverrideMaterials` with no mesh set): a renderer of the engine's empty mesh with that
/// material, so a script that builds the mesh later patches only `MeshRenderer.mesh`.
fn meshless_override(node: &NodeView<'_>, out: &mut MappedNode) {
    if node.get("mesh").is_some() || node.get("material_override").is_none() {
        return;
    }
    let Some(material) = material(node, out, "material_override") else {
        return;
    };
    let cast_shadows = cast_shadows(node, out);
    out.components.push(IxComponent::MeshRenderer {
        mesh: IxMeshRef {
            asset: IxId::new(concordia_assets::NO_MESH),
            sub_path: String::new(),
        },
        materials: vec![material],
        cast_shadows,
    });
}

/// The materials `drawn` uses on `node`, by surface.
pub(crate) fn drawn_materials(
    node: &NodeView<'_>,
    drawn: &Drawn,
    out: &mut MappedNode,
) -> Vec<IxId> {
    match &drawn.surfaces {
        Some(own) => data_materials(node, out, own),
        None => materials(node, out),
    }
}

/// The `instance uniform`s of the materials `node` draws with (problems aren't reported here:
/// the node's own mapping reports them).
pub(crate) fn node_instance_uniforms(node: &NodeView<'_>) -> Vec<InstanceUniform> {
    let mut scratch = MappedNode::default();
    let Some(drawn) = mesh(node, &mut scratch) else {
        return Vec::new();
    };
    uniforms_of(&drawn_materials(node, &drawn, &mut scratch), node)
}

/// The `instance uniform`s the materials `ids` declare.
fn uniforms_of(ids: &[IxId], node: &NodeView<'_>) -> Vec<InstanceUniform> {
    ids.iter()
        .flat_map(|m| material_instance_uniforms(m.as_str(), node.ctx))
        .collect()
}

/// The node's `instance_shader_parameters/*` values (M21 21.10), read against its materials'
/// `instance uniform`s; values without numbers are rejected.
fn instance_params(
    node: &NodeView<'_>,
    materials: &[IxId],
    out: &mut MappedNode,
) -> Option<MaterialParams> {
    let properties: Vec<(&str, &GodotVariant)> = node
        .properties
        .iter()
        .filter_map(|p| Some((p.key.strip_prefix(instance_uniform::PREFIX)?, &p.value)))
        .collect();
    if properties.is_empty() {
        return None;
    }
    let uniforms = uniforms_of(materials, node);
    let (params, unread) = instance_uniform::node_params(&properties, &uniforms);
    for name in unread {
        out.reject(
            ReportCategory::Material,
            &format!("{}{name}", instance_uniform::PREFIX),
            "the value has no numbers a per-instance parameter takes",
        );
    }
    Some(params)
}

/// What a node draws: a model's mesh, or a mesh held as data with its surfaces' materials.
pub(crate) struct Drawn {
    pub(crate) mesh: IxMeshRef,
    surfaces: Option<Vec<Option<IxId>>>,
    kind: SkinDrawn,
}

/// The mesh the node draws, else `None` (rejected unless absent).
fn mesh(node: &NodeView<'_>, out: &mut MappedNode) -> Option<Drawn> {
    mesh_at(
        node.resource("mesh"),
        node.get("mesh").is_some(),
        node.ctx,
        out,
    )
}

/// The mesh `resolved` names (`given`: the property is set), else `None` (rejected as `mesh`
/// unless absent).
pub(crate) fn mesh_at<'a>(
    resolved: Option<Resolved<'a>>,
    given: bool,
    ctx: &'a MapContext<'a>,
    out: &mut MappedNode,
) -> Option<Drawn> {
    if let Some(Resolved::Internal { file, resource }) = &resolved
        && ctx.models.contains(*file)
    {
        return model_mesh(file, resource, out).map(|mesh| Drawn {
            mesh,
            surfaces: None,
            kind: SkinDrawn::Model,
        });
    }
    if resolved.is_none() && !given {
        return None;
    }
    let res = resolved.as_ref().and_then(|r| Res::from_resolved(r, ctx));
    if let Some(res) = &res
        && let Some(data) = data_mesh(res, out)
    {
        return Some(Drawn {
            mesh: data.mesh,
            surfaces: Some(data.materials),
            kind: SkinDrawn::Data {
                weighted: data.weighted,
            },
        });
    }
    if out.rejected.iter().any(|r| r == "mesh") {
        return None;
    }
    let what = match (&resolved, &res) {
        (_, Some(res)) => format!("{} {}", res.type_name, res.id()),
        (Some(Resolved::External { path, type_name }), None) => format!("{type_name} {path}"),
        _ => "an unresolved reference".to_owned(),
    };
    out.reject(
        ReportCategory::Asset,
        "mesh",
        format!(
            "{what}: only instanced glTF, FBX and OBJ models, ArrayMesh resources and primitive \
             meshes are mapped (binary .res meshes and .obj Mesh resources aren't read); the node \
             draws nothing"
        ),
    );
    None
}

/// An instanced model's mesh: its one surface, or (several) a document mesh naming each, which
/// lowering draws surface by surface.
fn model_mesh(file: &ResPath, resource: &SubResource, out: &mut MappedNode) -> Option<IxMeshRef> {
    let surfaces: Vec<String> = resource
        .properties
        .iter()
        .find(|p| p.key == SURFACES)
        .and_then(|p| match &p.value {
            GodotVariant::PackedStringArray(s) => Some(s.clone()),
            _ => None,
        })
        .unwrap_or_default();
    let Some(first) = surfaces.first().cloned() else {
        out.reject(
            ReportCategory::Asset,
            "mesh",
            format!("{} has no surfaces", resource.id),
        );
        return None;
    };
    let asset = file_id(file);
    out.assets.push(file_asset(file, IxAssetKind::Model));
    if surfaces.len() == 1 {
        return Some(IxMeshRef {
            asset,
            sub_path: first,
        });
    }
    let id = IxId::new(format!("{}::{}", asset.as_str(), resource.id));
    out.meshes.push(IxMesh {
        id: id.clone(),
        name: resource.id.clone(),
        geometry: IxMeshGeometry::Model { asset, surfaces },
    });
    Some(IxMeshRef {
        asset: id,
        sub_path: String::new(),
    })
}

/// A data mesh's material per surface: `material_override` for all, else each surface's
/// override, else the mesh's own, else Godot's default.
fn data_materials(node: &NodeView<'_>, out: &mut MappedNode, own: &[Option<IxId>]) -> Vec<IxId> {
    if node.get("material_override").is_some() {
        let m = material(node, out, "material_override");
        return own
            .iter()
            .map(|_| m.clone().unwrap_or_else(default_material))
            .collect();
    }
    let overrides = surface_overrides(node);
    for (i, key) in overrides.iter().filter(|(i, _)| *i >= own.len()) {
        out.reject(
            ReportCategory::Material,
            key,
            format!(
                "surface {i} is overridden but the mesh has {} surfaces",
                own.len()
            ),
        );
    }
    own.iter()
        .enumerate()
        .map(|(k, mine)| {
            let set = overrides.iter().find(|(i, _)| *i == k);
            set.and_then(|(_, key)| material(node, out, key))
                .or_else(|| mine.clone())
                .unwrap_or_else(default_material)
        })
        .collect()
}

/// The engine's default material, which Godot's matches (white, rough, not metallic).
fn default_material() -> IxId {
    IxId::new("builtin:material/default")
}

/// The `surface_material_override/<i>` keys, by surface index.
fn surface_overrides<'n>(node: &NodeView<'n>) -> Vec<(usize, &'n str)> {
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
    surfaces
}

/// The material ids: `material_override`, else the surface overrides in surface order.
fn materials(node: &NodeView<'_>, out: &mut MappedNode) -> Vec<IxId> {
    if node.get("material_override").is_some() {
        return material(node, out, "material_override")
            .into_iter()
            .collect();
    }
    let mut ids = Vec::new();
    for (expected, (i, key)) in surface_overrides(node).into_iter().enumerate() {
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

/// The interchange id of the material property `key` of `node` names, if it resolves.
pub(crate) fn material_ref(node: &NodeView<'_>, key: &str) -> Option<IxId> {
    match node.resource(key)? {
        Resolved::External { path, .. } => Some(file_id(&path)),
        Resolved::Internal { file, resource } => {
            Some(IxId::new(format!("{}::{}", file_id(file), resource.id)))
        }
    }
}

/// The material property `key` names, as an interchange id.
pub(crate) fn material(node: &NodeView<'_>, out: &mut MappedNode, key: &str) -> Option<IxId> {
    match material_ref(node, key) {
        Some(id) => Some(id),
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

/// `GeometryInstance3D.cast_shadow` (on by default); double-sided and shadows-only reported.
pub(crate) fn cast_shadows(node: &NodeView<'_>, out: &mut MappedNode) -> bool {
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
