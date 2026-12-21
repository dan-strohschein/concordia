//! Meshes held as data (`IxDocument.meshes`, since 1.9) to generated GLBs: each surface is one
//! file (finished like an imported mesh: normals, MikkTSpace tangents, bounds), equal surfaces
//! share a file (`Ctx::generate_content`), and a component naming a mesh draws its first surface
//! on its node and each further surface on a child entity `<node>#surface/<k>`, with that
//! surface's material. A skinned mesh following a skeleton with rests is written with that
//! skeleton and its skin (since 1.12, M21 21.5), so it imports and plays like a skinned glTF;
//! its further surfaces are skinned children on the same skeleton (M21 21.5b).

use std::collections::BTreeMap;

use concordia_assets::MeshData;
use concordia_gen::glb::{GlbJoint, GlbModel, GlbSkin, write_glb_model};
use concordia_import_model::finish_mesh;
use glam::DMat4;

use super::PlannedContent;
use super::assets::Assets;
use super::ctx::{Ctx, entry, source};
use crate::id::IxId;
use crate::model::{
    IxComponent, IxDocument, IxMesh, IxMeshGeometry, IxMeshRef, IxMeshSurface, IxNode, IxSkeleton,
    IxSkinBind, IxTrs,
};
use crate::report::{ReportCategory, Severity};

/// The sub-asset a generated single-mesh GLB's mesh imports as.
pub(crate) const GLB_MESH: &str = "mesh/mesh/0";
/// The sub-asset a generated skinned GLB's skin imports as.
pub(crate) const GLB_SKIN: &str = "skin/0";

/// Each surface's generated asset key, by mesh id (none: the surface couldn't be written).
type Planned = BTreeMap<String, Vec<Option<IxMeshRef>>>;

/// A checked mesh as GLB bytes.
pub(crate) fn glb_bytes(mesh: &MeshData) -> Result<Vec<u8>, String> {
    mesh.validate().map_err(|e| e.to_string())?;
    concordia_gen::glb::write_glb(mesh).map_err(|e| e.to_string())
}

/// Plans every mesh's surfaces as generated GLBs (registered with `assets`) and points the
/// components and effects naming a mesh at them.
pub(crate) fn expand(doc: &mut IxDocument, assets: &mut Assets<'_>, ctx: &mut Ctx<'_>) {
    if doc.meshes.is_empty() {
        return;
    }
    let planned: Planned = doc
        .meshes
        .iter()
        .map(|m| (m.id.as_str().to_owned(), plan_mesh(m, assets, ctx)))
        .collect();
    let mut draw = Draw {
        planned: &planned,
        meshes: doc.meshes.iter().map(|m| (m.id.as_str(), m)).collect(),
        skeletons: doc.skeletons.iter().map(|s| (s.id.as_str(), s)).collect(),
        assets,
    };
    for scene in &mut doc.scenes {
        let container = scene.id.as_str().to_owned();
        draw.surfaces(&container, &mut scene.nodes, ctx);
    }
    for prefab in &mut doc.prefabs {
        let container = prefab.id.as_str().to_owned();
        draw.surfaces(&container, &mut prefab.nodes, ctx);
        draw.surfaces(&container, &mut prefab.added_nodes, ctx);
    }
    // Effects saved as resources draw their mesh particles the same way (M21 21.47).
    for effect in &mut doc.effects {
        effect
            .system
            .emitters
            .iter_mut()
            .filter_map(|p| p.mesh.as_mut())
            .for_each(|m| draw.first_surface(m));
    }
}

/// What pointing components at generated files reads.
struct Draw<'d, 'a, 'b> {
    planned: &'d Planned,
    meshes: BTreeMap<&'d str, &'d IxMesh>,
    skeletons: BTreeMap<&'d str, &'d IxSkeleton>,
    assets: &'a mut Assets<'b>,
}

/// One mesh's surfaces as sub-assets: a model's own, or generated files (problems are `Dropped`
/// entries on the mesh).
fn plan_mesh(mesh: &IxMesh, assets: &mut Assets<'_>, ctx: &mut Ctx<'_>) -> Vec<Option<IxMeshRef>> {
    if let IxMeshGeometry::Model { asset, surfaces } = &mesh.geometry {
        return surfaces
            .iter()
            .map(|sub| {
                Some(IxMeshRef {
                    asset: asset.clone(),
                    sub_path: sub.clone(),
                })
            })
            .collect();
    }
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
    let lods: Vec<bool> = match &mesh.geometry {
        IxMeshGeometry::Surfaces(s) => s.iter().map(|s| s.generate_lods).collect(),
        _ => Vec::new(),
    };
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
                if lods.get(k) == Some(&true) {
                    ctx.generated_settings(&key, serde_json::json!({ "lods": true }));
                }

                if !several {
                    // One file holds the whole mesh: scripts resolve it by its source path.
                    ctx.note_origin(&key, mesh.id.as_str());
                }
                keys.push(Some(IxMeshRef {
                    asset: IxId::new(&key),
                    sub_path: GLB_MESH.to_owned(),
                }));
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
        IxMeshGeometry::Model { .. } => Err("a model's surfaces aren't data".to_owned()),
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

impl Draw<'_, '_, '_> {
    /// Points mesh components at their first surface's file (a skinned one with its skin) and
    /// adds a child per further surface.
    fn surfaces(&mut self, container: &str, nodes: &mut Vec<IxNode>, ctx: &mut Ctx<'_>) {
        let mut added = Vec::new();
        for node in nodes.iter_mut() {
            let parent = SurfaceParent::of(node);
            for (c, comp) in node.components.iter_mut().enumerate() {
                let at = source(container, parent.id.as_str(), &format!("components[{c}]"));
                if let Some(meshes) = particle_meshes(comp) {
                    meshes.into_iter().for_each(|m| self.first_surface(m));
                    continue;
                }
                let instanced =
                    matches!(comp, IxComponent::InstancedMesh { .. }).then(|| comp.clone());
                let (mesh, materials, cast_shadows) = match comp {
                    IxComponent::MeshRenderer {
                        mesh,
                        materials,
                        cast_shadows,
                    } => (mesh, materials, Some(*cast_shadows)),
                    IxComponent::SkinnedMesh {
                        mesh,
                        materials,
                        skeleton,
                        skin,
                        binds,
                    } => {
                        let wanted = Wanted {
                            skeleton: skeleton.as_ref().map(|s| s.as_str()),
                            binds,
                        };
                        if let Some(made) = self.skinned(mesh, &wanted, &at, ctx) {
                            let all = std::mem::take(materials);
                            *materials = material_of(&all, made.surface);
                            for (k, key) in self.further(mesh, made.surface) {
                                let drawn = material_of(&all, k);
                                let child = match self.skinned_surface(mesh, k, &wanted, &at, ctx) {
                                    Some(m) => parent.skinned_child(k, m, drawn, skeleton.clone()),
                                    None => parent.child(k, &key, drawn, true),
                                };
                                added.push(child);
                            }
                            *skin = Some(made.skin);
                            *mesh = made.mesh;
                            continue;
                        }
                        if let Some(model_skin) = skin.clone()
                            && let Some(rest) = self.model_surfaces(mesh)
                        {
                            let all = std::mem::take(materials);
                            *materials = material_of(&all, 0);
                            for (k, key) in rest.into_iter().enumerate().skip(1) {
                                let made = Made {
                                    mesh: key,
                                    skin: model_skin.clone(),
                                    surface: k,
                                };
                                let drawn = material_of(&all, k);
                                added.push(parent.skinned_child(k, made, drawn, skeleton.clone()));
                            }
                            continue;
                        }
                        (mesh, materials, None)
                    }
                    IxComponent::InstancedMesh {
                        mesh, materials, ..
                    } => (mesh, materials, None),
                    _ => continue,
                };
                let Some(surfaces) = self.planned.get(mesh.asset.as_str()) else {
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
                *mesh = key.clone();
                let rest: Vec<(usize, &IxMeshRef)> = drawn.collect();
                if rest.is_empty() {
                    continue;
                }
                if let Some(template) = &instanced {
                    for (k, key) in rest {
                        let drawn = instanced_surface(template, key, material_of(&all, k));
                        added.push(parent.surface_node(k, drawn));
                    }
                    continue;
                }
                let Some(cast_shadows) = cast_shadows else {
                    ctx.report(entry(
                        Severity::Approximated,
                        ReportCategory::Component,
                        at,
                        "mesh_surfaces",
                        format!(
                            "the mesh has {} surfaces; skinned meshes without weights draw the first",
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

    /// Points a particle mesh at its first drawn surface's file (particles draw one mesh).
    fn first_surface(&self, mesh: &mut IxMeshRef) {
        let first = self
            .planned
            .get(mesh.asset.as_str())
            .and_then(|s| s.iter().flatten().next());
        if let Some(key) = first {
            *mesh = key.clone();
        }
    }

    /// The skinned GLB of a data mesh's first drawn surface, if it has joint weights, written
    /// with its skeleton and skin; `None` (reported when it has weights) draws it static.
    fn skinned(
        &mut self,
        mesh: &IxMeshRef,
        wanted: &Wanted<'_>,
        at: &crate::report::SourceRef,
        ctx: &mut Ctx<'_>,
    ) -> Option<Made> {
        let surface = self
            .planned
            .get(mesh.asset.as_str())?
            .iter()
            .position(Option::is_some)?;
        self.skinned_surface(mesh, surface, wanted, at, ctx)
    }

    /// A model mesh's surfaces (its first pointed at by `mesh` already), or `None` for others.
    fn model_surfaces(&self, mesh: &mut IxMeshRef) -> Option<Vec<IxMeshRef>> {
        let ix = self.meshes.get(mesh.asset.as_str())?;
        if !matches!(ix.geometry, IxMeshGeometry::Model { .. }) {
            return None;
        }
        let surfaces: Vec<IxMeshRef> = self
            .planned
            .get(mesh.asset.as_str())?
            .iter()
            .flatten()
            .cloned()
            .collect();
        *mesh = surfaces.first()?.clone();
        Some(surfaces)
    }

    /// The written surfaces of `mesh` after `first`, with their static files.
    fn further(&self, mesh: &IxMeshRef, first: usize) -> Vec<(usize, IxMeshRef)> {
        let planned = self.planned.get(mesh.asset.as_str());
        planned
            .into_iter()
            .flatten()
            .enumerate()
            .skip(first + 1)
            .filter_map(|(k, key)| Some((k, key.clone()?)))
            .collect()
    }

    /// Surface `surface` of `mesh` skinned (M21 21.5b: each surface of a skinned mesh is),
    /// or `None` when it has no joint weights or can't be (reported: it draws static).
    fn skinned_surface(
        &mut self,
        mesh: &IxMeshRef,
        surface: usize,
        wanted: &Wanted<'_>,
        at: &crate::report::SourceRef,
        ctx: &mut Ctx<'_>,
    ) -> Option<Made> {
        let ix = *self.meshes.get(mesh.asset.as_str())?;
        let IxMeshGeometry::Surfaces(surfaces) = &ix.geometry else {
            return None;
        };
        let data = surfaces.get(surface)?;
        if data.joints.is_empty() {
            return None;
        }
        let made = wanted
            .skeleton
            .and_then(|s| self.skeletons.get(s))
            .ok_or_else(|| "it follows no skeleton the document holds".to_owned())
            .and_then(|skeleton| skinned_glb(data, skeleton, wanted.binds))
            .and_then(|bytes| {
                let name = match surface {
                    0 => format!("{}_skinned", ix.name),
                    k => format!("{}_{k}_skinned", ix.name),
                };
                ctx.generate_content("meshes", &name, "glb", PlannedContent::Bytes(bytes))
                    .map(|(_, key)| key)
                    .ok_or_else(|| "no file name is free".to_owned())
            });
        match made {
            Ok(key) => {
                self.assets.add_generated(&key);
                let sub = |path: &str| IxMeshRef {
                    asset: IxId::new(&key),
                    sub_path: path.to_owned(),
                };
                Some(Made {
                    mesh: sub(GLB_MESH),
                    skin: sub(GLB_SKIN),
                    surface,
                })
            }
            Err(why) => {
                ctx.report(entry(
                    Severity::Approximated,
                    ReportCategory::Animation,
                    at.clone(),
                    "mesh_skin",
                    format!(
                        "surface {surface} of mesh {} is drawn unskinned: {why}",
                        ix.name
                    ),
                ));
                None
            }
        }
    }
}

/// What a skinned mesh component asks for.
struct Wanted<'c> {
    skeleton: Option<&'c str>,
    binds: &'c [IxSkinBind],
}

/// A written skinned GLB: its mesh and skin, and the surface it draws.
struct Made {
    mesh: IxMeshRef,
    skin: IxMeshRef,
    surface: usize,
}

/// One surface skinned to `skeleton` by `binds`, finished and written as GLB bytes.
fn skinned_glb(
    surface: &IxMeshSurface,
    skeleton: &IxSkeleton,
    binds: &[IxSkinBind],
) -> Result<Vec<u8>, String> {
    let (skin, joint_of) = glb_skin(skeleton, binds)?;
    let mut data = mesh_data(surface);
    data.weights = surface.weights.clone();
    data.joints = surface
        .joints
        .iter()
        .enumerate()
        .map(|(v, js)| remap(v, js, &joint_of))
        .collect::<Result<_, String>>()?;
    finish_mesh(&mut data)?;
    data.validate().map_err(|e| e.to_string())?;
    let model = GlbModel {
        skin: Some(&skin),
        ..GlbModel::mesh(&data)
    };
    write_glb_model(&model).map_err(|e| e.to_string())
}

/// Vertex `v`'s bind indices as joint indices.
fn remap(v: usize, js: &[u16; 4], joint_of: &[u16]) -> Result<[u16; 4], String> {
    let mut out = [0u16; 4];
    for (o, &j) in out.iter_mut().zip(js) {
        *o = *joint_of.get(usize::from(j)).ok_or_else(|| {
            format!(
                "vertex {v} names joint {j}; the skin has {}",
                joint_of.len()
            )
        })?;
    }
    Ok(out)
}

/// The skeleton as GLB joints with each bind's inverse bind, and each bind's joint index.
pub(crate) fn glb_skin(
    skeleton: &IxSkeleton,
    binds: &[IxSkinBind],
) -> Result<(GlbSkin, Vec<u16>), String> {
    let mut skin = GlbSkin::new(rest_joints(skeleton)?).map_err(|e| e.to_string())?;
    let rest: Vec<DMat4> = skin.rest_models().iter().map(|m| m.inverse()).collect();
    let pairs = bound_joints(skeleton, binds, &rest)?;
    let mut set: BTreeMap<usize, DMat4> = BTreeMap::new();
    for (j, m) in &pairs {
        if set
            .insert(*j, *m)
            .is_some_and(|old| !old.abs_diff_eq(*m, 1e-6))
        {
            return Err(format!(
                "bone {:?} is bound twice at different poses",
                skeleton.bones[*j]
            ));
        }
    }
    for (j, joint) in skin.joints.iter_mut().enumerate() {
        let m = set.get(&j).copied().unwrap_or(rest[j]);
        joint.inverse_bind = m.to_cols_array().map(|v| v as f32);
    }
    let skin = GlbSkin::new(skin.joints).map_err(|e| e.to_string())?;
    let joint_of = pairs
        .iter()
        .map(|(j, _)| u16::try_from(*j).map_err(|_| "too many bones".to_owned()))
        .collect::<Result<_, String>>()?;
    Ok((skin, joint_of))
}

/// Each bind's joint and inverse bind (no binds: every bone at its rest, `rest` inverted).
fn bound_joints(
    skeleton: &IxSkeleton,
    binds: &[IxSkinBind],
    rest: &[DMat4],
) -> Result<Vec<(usize, DMat4)>, String> {
    if binds.is_empty() {
        return Ok(rest.iter().copied().enumerate().collect());
    }
    binds
        .iter()
        .map(|b| {
            let j = skeleton
                .bones
                .iter()
                .position(|n| *n == b.bone)
                .ok_or_else(|| {
                    format!("the skin binds bone {:?}, which the skeleton lacks", b.bone)
                })?;
            let m = b
                .inverse_bind
                .map_or(rest[j], |m| DMat4::from_cols_array(&m));
            if !m.is_finite() {
                return Err(format!("bone {:?}'s inverse bind isn't finite", b.bone));
            }
            Ok((j, m))
        })
        .collect()
}

/// Each bone as a joint at its rest; parents come first.
fn rest_joints(skeleton: &IxSkeleton) -> Result<Vec<GlbJoint>, String> {
    if skeleton.bones.is_empty() || skeleton.rests.len() != skeleton.bones.len() {
        return Err(format!(
            "skeleton {} has {} bones and {} rests",
            skeleton.name,
            skeleton.bones.len(),
            skeleton.rests.len()
        ));
    }
    skeleton
        .bones
        .iter()
        .zip(&skeleton.rests)
        .map(|(name, rest)| {
            let t = &rest.transform;
            Ok(GlbJoint {
                parent: rest.parent.map(|p| p as usize),
                translation: t.translation.map(|v| v as f32),
                rotation: t.rotation.map(|v| v as f32),
                scale: t.scale.map(|v| v as f32),
                ..GlbJoint::new(name, None, [0.0; 3])
            })
        })
        .collect()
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
    fn child(
        &self,
        k: usize,
        mesh: &IxMeshRef,
        materials: Vec<IxId>,
        cast_shadows: bool,
    ) -> IxNode {
        self.surface_node(
            k,
            IxComponent::MeshRenderer {
                mesh: mesh.clone(),
                materials,
                cast_shadows,
            },
        )
    }

    /// The child drawing skinned surface `k` on the node's skeleton.
    fn skinned_child(
        &self,
        k: usize,
        made: Made,
        materials: Vec<IxId>,
        skeleton: Option<IxId>,
    ) -> IxNode {
        self.surface_node(
            k,
            IxComponent::SkinnedMesh {
                mesh: made.mesh,
                materials,
                skeleton,
                skin: Some(made.skin),
                binds: Vec::new(),
            },
        )
    }

    /// The child entity `<node>#surface/<k>` holding `component`.
    fn surface_node(&self, k: usize, component: IxComponent) -> IxNode {
        IxNode {
            id: IxId::new(format!("{}#surface/{k}", self.id.as_str())),
            name: format!("{}_surface_{k}", self.name),
            parent: Some(self.id.clone()),
            transform: IxTrs::IDENTITY,
            active: true,
            visible: true,
            tags: Vec::new(),
            layer: self.layer,
            collision: None,
            pickable: true,
            components: vec![component],
            prefab_instance: None,
            instance_of: Vec::new(),
        }
    }
}

/// `template` (an instanced mesh) drawing surface file `key` with `materials`: the same
/// instances, colours and custom data (M21 21.11).
fn instanced_surface(template: &IxComponent, key: &IxMeshRef, materials: Vec<IxId>) -> IxComponent {
    let mut out = template.clone();
    if let IxComponent::InstancedMesh {
        mesh,
        materials: own,
        ..
    } = &mut out
    {
        *mesh = key.clone();
        *own = materials;
    }
    out
}

/// The meshes a particle component draws (M21 21.22), or `None` for other components.
fn particle_meshes(c: &mut IxComponent) -> Option<Vec<&mut IxMeshRef>> {
    match c {
        IxComponent::Particles(p) => Some(p.mesh.iter_mut().collect()),
        IxComponent::ParticleSystem(s) => Some(
            s.emitters
                .iter_mut()
                .filter_map(|p| p.mesh.as_mut())
                .collect(),
        ),
        _ => None,
    }
}
