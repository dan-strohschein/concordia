//! `SurfaceMesh`: a mesh of several surfaces, each drawn with its own material (Godot's
//! `ArrayMesh`). Each surface is one transient mesh, as the importers make one mesh per glTF
//! primitive or Godot surface: surface 0 draws on the shown entity, each further surface on a
//! child entity, so the renderer sees only ordinary `MeshRenderer`s.

use concordia_core::id::EntityId;
use concordia_core::transient::{TRANSIENT_PREFIX, TransientId, TransientKind};
use concordia_script_protocol::Target;
use concordia_script_protocol::asset::{MeshArrays, MeshPatch};
use serde::{Deserialize, Serialize};

use crate::RunCtx;
use crate::ctx::value;
use crate::scene::{MeshRenderer, Name, Parent, Transform};

/// One surface: its mesh and the material it draws with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Surface {
    /// The surface's transient mesh.
    pub mesh: TransientId,
    /// Its material reference (`asset:…`, `builtin:…` or `transient:material/…`).
    pub material: String,
}

/// A mesh of surfaces, kept by the module (store the references in a component between runs).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SurfaceMesh {
    surfaces: Vec<Surface>,
}

impl SurfaceMesh {
    /// A mesh with no surfaces.
    pub fn new() -> Self {
        Self::default()
    }

    /// The mesh of `surfaces` made before (e.g. read back from a component).
    pub fn from_surfaces(surfaces: Vec<Surface>) -> Result<Self, String> {
        for s in &surfaces {
            check_mesh(s.mesh)?;
            check_material(&s.material)?;
        }
        Ok(Self { surfaces })
    }

    /// The surfaces, in order.
    pub fn surfaces(&self) -> &[Surface] {
        &self.surfaces
    }

    /// How many surfaces it has (Godot's `get_surface_count`).
    pub fn surface_count(&self) -> usize {
        self.surfaces.len()
    }

    /// Makes a surface from `arrays`, drawn with `material`; returns its index.
    pub fn add_surface(
        &mut self,
        ctx: &mut RunCtx<'_>,
        arrays: MeshArrays,
        material: &str,
    ) -> Result<usize, String> {
        check_material(material)?;
        let mesh = ctx.create_mesh(arrays)?;
        self.surfaces.push(Surface {
            mesh,
            material: material.to_owned(),
        });
        Ok(self.surfaces.len() - 1)
    }

    /// Replaces surface `index`'s arrays whole.
    pub fn replace_surface(
        &self,
        ctx: &mut RunCtx<'_>,
        index: usize,
        arrays: MeshArrays,
    ) -> Result<(), String> {
        ctx.replace_mesh(self.surface(index)?.mesh, arrays)
    }

    /// Replaces part of surface `index`'s streams or indices.
    pub fn patch_surface(
        &self,
        ctx: &mut RunCtx<'_>,
        index: usize,
        patch: MeshPatch,
    ) -> Result<(), String> {
        ctx.patch_mesh(self.surface(index)?.mesh, patch)
    }

    /// Sets surface `index`'s material for later [`show`](Self::show)s (an entity already
    /// showing it keeps its `MeshRenderer.material` until written).
    pub fn set_material(&mut self, index: usize, material: &str) -> Result<(), String> {
        check_material(material)?;
        let n = self.surfaces.len();
        let surface = self.surfaces.get_mut(index).ok_or_else(|| past(index, n))?;
        surface.material = material.to_owned();
        Ok(())
    }

    /// Draws the mesh on existing entity `entity`: surface 0 in its `MeshRenderer`, surface `i`
    /// on a new child named `surface <i>`. Returns the children's pending targets, in order.
    pub fn show(&self, ctx: &mut RunCtx<'_>, entity: EntityId) -> Result<Vec<Target>, String> {
        let (first, rest) = self
            .surfaces
            .split_first()
            .ok_or("surface mesh: no surfaces to show")?;
        let renderer = |s: &Surface| MeshRenderer::new(s.mesh.to_string(), s.material.clone());
        // Encode everything first so an error records nothing.
        let children = rest
            .iter()
            .enumerate()
            .map(|(i, s)| {
                Ok(vec![
                    value(&Name(format!("surface {}", i + 1)))?,
                    value(&Transform::default())?,
                    value(&Parent(entity))?,
                    value(&renderer(s))?,
                ])
            })
            .collect::<Result<Vec<_>, String>>()?;
        ctx.insert(entity, &renderer(first))?;
        Ok(children.into_iter().map(|c| ctx.spawn(c)).collect())
    }

    /// Releases every surface's mesh (stop drawing them first); the materials are the caller's.
    pub fn release(self, ctx: &mut RunCtx<'_>) -> Result<(), String> {
        self.surfaces.iter().try_for_each(|s| ctx.release(s.mesh))
    }

    fn surface(&self, index: usize) -> Result<&Surface, String> {
        self.surfaces
            .get(index)
            .ok_or_else(|| past(index, self.surfaces.len()))
    }
}

fn past(index: usize, n: usize) -> String {
    format!("surface {index}: the mesh has {n} surfaces")
}

fn check_mesh(id: TransientId) -> Result<(), String> {
    match id.kind() {
        TransientKind::Mesh => Ok(()),
        other => Err(format!("surface mesh: {id} is a {other}, not a mesh")),
    }
}

/// A material reference: non-empty, and a transient one names a material.
fn check_material(material: &str) -> Result<(), String> {
    if material.is_empty() {
        return Err("surface material: empty reference".to_owned());
    }
    if !material.starts_with(TRANSIENT_PREFIX) {
        return Ok(());
    }
    let id: TransientId = material
        .parse()
        .map_err(|e| format!("surface material: {e}"))?;
    match id.kind() {
        TransientKind::Material => Ok(()),
        other => Err(format!(
            "surface material: {id} is a {other}, not a material"
        )),
    }
}
