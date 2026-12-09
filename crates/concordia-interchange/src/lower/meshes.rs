//! Meshes held as data (`IxDocument.meshes`, since 1.9) to generated GLBs: each surface is one
//! file (finished like an imported mesh: normals, MikkTSpace tangents, bounds), equal surfaces
//! share a file (`Ctx::generate_content`), and a component naming a mesh draws its first surface
//! on its node and each further surface on a child entity `<node>#surface/<k>`, with that
//! surface's material.

use std::collections::BTreeMap;

use concordia_assets::MeshData;
use concordia_import_model::finish_mesh;

use super::PlannedContent;
use super::assets::Assets;
use super::ctx::{Ctx, entry, source};
use crate::id::IxId;
use crate::model::{IxComponent, IxDocument, IxMesh, IxMeshGeometry, IxMeshSurface, IxNode, IxTrs};
use crate::report::{ReportCategory, Severity};

/// The sub-asset a generated single-mesh GLB's mesh imports as.
pub(crate) const GLB_MESH: &str = "mesh/mesh/0";

/// Each surface's generated asset key, by mesh id (none: the surface couldn't be written).
type Planned = BTreeMap<String, Vec<Option<String>>>;

/// A checked mesh as GLB bytes.
pub(crate) fn glb_bytes(mesh: &MeshData) -> Result<Vec<u8>, String> {
    mesh.validate().map_err(|e| e.to_string())?;
    concordia_gen::glb::write_glb(mesh).map_err(|e| e.to_string())
}

/// Plans every mesh's surfaces as generated GLBs (registered with `assets`) and points the
/// components naming a mesh at them.
pub(crate) fn expand(doc: &mut IxDocument, assets: &mut Assets<'_>, ctx: &mut Ctx<'_>) {
    if doc.meshes.is_empty() {
        return;
    }
    let planned: Planned = doc
        .meshes
        .iter()
        .map(|m| (m.id.as_str().to_owned(), plan_mesh(m, assets, ctx)))
        .collect();
    for scene in &mut doc.scenes {
        let container = scene.id.as_str().to_owned();
        draw_surfaces(&container, &mut scene.nodes, &planned, ctx);
    }
    for prefab in &mut doc.prefabs {
        let container = prefab.id.as_str().to_owned();
        draw_surfaces(&container, &mut prefab.nodes, &planned, ctx);
        draw_surfaces(&container, &mut prefab.added_nodes, &planned, ctx);
    }
}

/// One mesh's surface files; problems are `Dropped` entries on the mesh.
fn plan_mesh(mesh: &IxMesh, assets: &mut Assets<'_>, ctx: &mut Ctx<'_>) -> Vec<Option<String>> {
    let at = source(mesh.id.as_str(), "", "geometry");
    let surfaces = match surfaces(&mesh.geometry) {
        Ok(s) => s,
        Err(why) => {
            ctx.report(entry(
                Severity::Dropped,
                ReportCategory::Asset,
                at,
                "mesh",
                format!("mesh {} can't be built: {why}; nothing draws it", mesh.name),
            ));
            return Vec::new();
        }
    };
    report_skin(mesh, &at, ctx);
    let several = surfaces.len() > 1;
    let mut keys = Vec::new();
    for (k, mut data) in surfaces.into_iter().enumerate() {
        let name = match several {
            true => format!("{}_{k}", mesh.name),
            false => mesh.name.clone(),
        };
        let bytes = finish_mesh(&mut data).and_then(|()| glb_bytes(&data));
        let key = bytes.and_then(|b| {
            ctx.generate_content("meshes", &name, "glb", PlannedContent::Bytes(b))
                .map(|(_, key)| key)
                .ok_or_else(|| "no file name is free".to_owned())
        });
        match key {
            Ok(key) => {
                assets.add_generated(&key);
                keys.push(Some(key));
            }
            Err(why) => {
                ctx.report(entry(
                    Severity::Dropped,
                    ReportCategory::Asset,
                    at.clone(),
                    "mesh_surface",
                    format!("surface {k} of mesh {} can't be written: {why}", mesh.name),
                ));
                keys.push(None);
            }
        }
    }
    keys
}

/// Joint weights stay in the document; the generated mesh is static until skins are wired.
fn report_skin(mesh: &IxMesh, at: &crate::report::SourceRef, ctx: &mut Ctx<'_>) {
    let IxMeshGeometry::Surfaces(surfaces) = &mesh.geometry else {
        return;
    };
    if surfaces.iter().any(|s| !s.joints.is_empty()) {
        ctx.report(entry(
            Severity::Approximated,
            ReportCategory::Asset,
            at.clone(),
            "mesh_skin",
            format!(
                "mesh {} has joint weights; its generated mesh is drawn unskinned",
                mesh.name
            ),
        ));
    }
}

/// The mesh data of each surface (a primitive is one; joint weights are left out).
fn surfaces(geometry: &IxMeshGeometry) -> Result<Vec<MeshData>, String> {
    match geometry {
        IxMeshGeometry::Primitive { shape, flip_faces } => {
            let mut mesh = shape.build().map_err(|e| e.to_string())?;
            if *flip_faces {
                concordia_assets::flip_faces(&mut mesh);
            }
            Ok(vec![mesh])
        }
        IxMeshGeometry::Surfaces(s) if s.is_empty() => Err("it has no surfaces".to_owned()),
        IxMeshGeometry::Surfaces(s) => Ok(s.iter().map(mesh_data).collect()),
    }
}

fn mesh_data(s: &IxMeshSurface) -> MeshData {
    MeshData {
        positions: s.positions.clone(),
        normals: s.normals.clone(),
        tangents: s.tangents.clone(),
        uv0: s.uv0.clone(),
        uv1: s.uv1.clone(),
        colors: s.colors.clone(),
        indices: s.indices.clone(),
        ..MeshData::default()
    }
}

/// Points mesh components at their first surface's file and adds a child per further surface.
fn draw_surfaces(container: &str, nodes: &mut Vec<IxNode>, planned: &Planned, ctx: &mut Ctx<'_>) {
    let mut added = Vec::new();
    for node in nodes.iter_mut() {
        let parent = SurfaceParent::of(node);
        for (c, comp) in node.components.iter_mut().enumerate() {
            let (mesh, materials, cast_shadows) = match comp {
                IxComponent::MeshRenderer {
                    mesh,
                    materials,
                    cast_shadows,
                } => (mesh, materials, Some(*cast_shadows)),
                IxComponent::SkinnedMesh {
                    mesh, materials, ..
                }
                | IxComponent::InstancedMesh {
                    mesh, materials, ..
                } => (mesh, materials, None),
                _ => continue,
            };
            let Some(surfaces) = planned.get(mesh.asset.as_str()) else {
                continue;
            };
            let mut drawn = surfaces
                .iter()
                .enumerate()
                .filter_map(|(k, s)| s.as_ref().map(|s| (k, s)));
            let Some((first, key)) = drawn.next() else {
                continue;
            };
            let all = std::mem::take(materials);
            *materials = material_of(&all, first);
            mesh.asset = IxId::new(key);
            mesh.sub_path = GLB_MESH.to_owned();
            let rest: Vec<(usize, &String)> = drawn.collect();
            if rest.is_empty() {
                continue;
            }
            let at = source(container, parent.id.as_str(), &format!("components[{c}]"));
            let Some(cast_shadows) = cast_shadows else {
                ctx.report(entry(
                    Severity::Approximated,
                    ReportCategory::Component,
                    at,
                    "mesh_surfaces",
                    format!(
                        "the mesh has {} surfaces; skinned and instanced meshes draw the first",
                        rest.len() + 1
                    ),
                ));
                continue;
            };
            for (k, key) in rest {
                added.push(parent.child(k, key, material_of(&all, k), cast_shadows));
            }
        }
    }
    nodes.extend(added);
}

/// Surface `k`'s material, if the component names one.
fn material_of(all: &[IxId], k: usize) -> Vec<IxId> {
    all.get(k).cloned().into_iter().collect()
}

/// What a surface's child entity takes from its node (activity and visibility it inherits).
struct SurfaceParent {
    id: IxId,
    name: String,
    layer: Option<u32>,
}

impl SurfaceParent {
    fn of(node: &IxNode) -> Self {
        Self {
            id: node.id.clone(),
            name: node.name.clone(),
            layer: node.layer,
        }
    }

    /// The child drawing surface `k` (generated asset `key`).
    fn child(&self, k: usize, key: &str, materials: Vec<IxId>, cast_shadows: bool) -> IxNode {
        IxNode {
            id: IxId::new(format!("{}#surface/{k}", self.id.as_str())),
            name: format!("{}_surface_{k}", self.name),
            parent: Some(self.id.clone()),
            transform: IxTrs::IDENTITY,
            active: true,
            visible: true,
            tags: Vec::new(),
            layer: self.layer,
            components: vec![IxComponent::MeshRenderer {
                mesh: crate::model::IxMeshRef {
                    asset: IxId::new(key),
                    sub_path: GLB_MESH.to_owned(),
                },
                materials,
                cast_shadows,
            }],
            prefab_instance: None,
            instance_of: Vec::new(),
        }
    }
}
