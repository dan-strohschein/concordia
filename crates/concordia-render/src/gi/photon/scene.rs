//! Photon's scene representation (M9 9.4a): each mesh's distance field (built when the mesh
//! arrives), the fields' GPU atlas (9.1b) and the global clipmap composed from the drawn
//! instances (9.2b), with instances tracked so only the bricks a move, an arrival or a departure
//! touches are rebuilt.

use std::collections::BTreeMap;

use concordia_assets::{AssetRef, MeshData};
use concordia_core::id::EntityId;
use concordia_core::math::{Mat4, Vec3};
use concordia_photon::clipmap::ClipmapSettings;
use concordia_rhi::{Command, Device};
use concordia_sdf::{MeshSdf, SdfSettings};
use concordia_shaders::ShaderCompiler;

use super::clipmap_gpu::{ClipInstance, GpuClipmap};
use super::sdf_atlas::SdfAtlas;
use super::tracer::FarField;
use crate::gi::hardware::HardwareScene;
use crate::gi::{GiInstance, GiScene};
use crate::{RenderError, RenderWorld};

/// The scene's fields and clipmap.
pub(crate) struct PhotonScene {
    fields: BTreeMap<AssetRef, MeshSdf>,
    atlas: SdfAtlas,
    /// The atlas no longer holds every field.
    repack: bool,
    clipmap: GpuClipmap,
    /// Each drawn instance's mesh and placement last frame.
    placed: BTreeMap<EntityId, (AssetRef, Mat4)>,
    /// The proxies as acceleration structures, on devices with ray queries (9.5b).
    hardware: Option<(GiScene, HardwareScene)>,
    tlas: Option<u32>,
}

impl PhotonScene {
    /// An empty scene: an atlas of `atlas_side`³ brick slots and a clipmap with `clip`.
    pub(crate) fn new(
        device: &dyn Device,
        compiler: &dyn ShaderCompiler,
        clip: ClipmapSettings,
        atlas_side: u32,
    ) -> Result<Self, RenderError> {
        Ok(Self {
            fields: BTreeMap::new(),
            atlas: SdfAtlas::new(device, atlas_side)?,
            repack: false,
            clipmap: GpuClipmap::new(device, compiler, clip)?,
            placed: BTreeMap::new(),
            hardware: device
                .caps()
                .ray_tracing
                .then(|| (GiScene::default(), HardwareScene::default())),
            tlas: None,
        })
    }

    /// Whether mesh `reference` has its field.
    pub(crate) fn holds(&self, reference: &AssetRef) -> bool {
        self.fields.contains_key(reference)
    }

    /// Builds mesh `reference`'s field.
    pub(crate) fn add_mesh(
        &mut self,
        reference: &AssetRef,
        mesh: &MeshData,
    ) -> Result<(), RenderError> {
        let field = MeshSdf::build(&mesh.positions, &mesh.indices, &SdfSettings::default())
            .map_err(|e| RenderError::InvalidSettings(format!("{reference}: {e}")))?;
        self.fields.insert(reference.clone(), field);
        self.repack = true;
        if let Some((proxies, _)) = &mut self.hardware {
            proxies
                .add_mesh(reference, mesh)
                .map_err(|e| RenderError::InvalidSettings(format!("{reference}: {e}")))?;
        }
        Ok(())
    }

    /// Drops mesh `reference`'s field and proxy; the atlas repacks next frame.
    pub(crate) fn forget_mesh(&mut self, reference: &AssetRef) {
        if self.fields.remove(reference).is_some() {
            self.repack = true;
        }
        if let Some((proxies, _)) = &mut self.hardware {
            proxies.remove_mesh(reference);
        }
    }

    /// This frame's clipmap work round `eye`: the atlas repacked when fields arrived, the bricks
    /// near instances that moved, came or went marked, and the dirty bricks rebuilt.
    pub(crate) fn prepare(
        &mut self,
        device: &dyn Device,
        world: &RenderWorld,
        eye: Vec3,
    ) -> Result<Vec<Command>, RenderError> {
        if self.repack {
            let fields: Vec<&MeshSdf> = self.fields.values().collect();
            self.atlas.set_fields(device, &fields)?;
            self.repack = false;
            // Records moved: every instance is rebuilt.
            self.placed.clear();
        }
        self.clipmap.follow(eye);
        let mut now = BTreeMap::new();
        for draw in &world.draws {
            if self.fields.contains_key(&draw.mesh) {
                now.insert(draw.entity, (draw.mesh.clone(), draw.world));
            }
        }
        let gone = self
            .placed
            .iter()
            .filter(|(e, was)| now.get(*e) != Some(*was));
        let came = now
            .iter()
            .filter(|(e, is)| self.placed.get(*e) != Some(*is));
        let changed: Vec<(AssetRef, Mat4)> = gone.chain(came).map(|(_, p)| p.clone()).collect();
        for placement in &changed {
            self.mark(placement);
        }
        let order: Vec<&AssetRef> = self.fields.keys().collect();
        let instances: Vec<ClipInstance<'_>> = now
            .values()
            .map(|(mesh, world)| ClipInstance {
                field: &self.fields[mesh],
                first_record: self
                    .atlas
                    .first_record(order.iter().position(|m| *m == mesh).unwrap_or(0)),
                world: *world,
            })
            .collect();
        let list = self
            .clipmap
            .update(device, self.atlas.refs(), &instances, usize::MAX)?;
        self.placed = now;
        self.sync_hardware(device, world)?;
        Ok(list.commands)
    }

    /// The proxies' top level, rebuilt as instances change (with ray queries).
    fn sync_hardware(
        &mut self,
        device: &dyn Device,
        world: &RenderWorld,
    ) -> Result<(), RenderError> {
        let Some((proxies, hardware)) = &mut self.hardware else {
            return Ok(());
        };
        let instances: Vec<GiInstance> = world
            .draws
            .iter()
            .filter(|d| proxies.has_mesh(&d.mesh))
            .map(|d| GiInstance {
                mesh: d.mesh.clone(),
                material: d.material.clone(),
                world: d.world,
            })
            .collect();
        proxies.update(&instances);
        self.tlas = match instances.is_empty() {
            true => None,
            false => Some(hardware.sync(device, proxies)?),
        };
        Ok(())
    }

    /// The proxies' top level's bindless index (with ray queries, once something is placed).
    pub(crate) fn tlas(&self) -> Option<u32> {
        self.tlas
    }

    /// Marks the bricks near an instance's placement.
    fn mark(&mut self, (mesh, world): &(AssetRef, Mat4)) {
        let Some(field) = self.fields.get(mesh) else {
            return;
        };
        let (lo, hi) = self.clipmap.world_bounds(&ClipInstance {
            field,
            first_record: 0,
            world: *world,
        });
        self.clipmap.mark_changed(lo, hi);
    }

    /// The far field beyond the clipmap (M9 9.8b2): its instances and the fields' atlas.
    pub(crate) fn far_field(&self) -> FarField {
        let [rows, count] = self.clipmap.far_refs();
        let [fields, tables, atlas] = self.atlas.refs();
        FarField {
            rows,
            count,
            fields,
            tables,
            atlas,
        }
    }

    /// The clipmap as Sparx's `scene_sdf` binds it (M11 11.8.2).
    pub(crate) fn sparx_clipmap(
        &self,
    ) -> Option<(
        concordia_rhi::Buffer,
        concordia_sparx::interface::SdfClipmapInputs,
    )> {
        self.clipmap.sparx_view()
    }

    /// The clipmap's parameter block and level count (`clipmap.slang`'s `clip_visible`).
    pub(crate) fn clip_refs(&self) -> [u32; 2] {
        [self.clipmap.params_index(), self.clipmap.levels()]
    }
}
