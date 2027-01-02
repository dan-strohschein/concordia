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
use crate::gi::GiScene;
use crate::gi::scene::Walk;
use crate::gi::scene_gpu::{RayScene, SharedScene};
use crate::kinds::Kinds;
use crate::{RenderError, RenderWorld, by_key};

/// A drawn instance's field (its place among the scene's) and placement.
type Placed = (u32, Mat4);

/// Who reads the frame's distance field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Field {
    /// Something does.
    Always,
    /// Rays, where there are no ray queries.
    WithoutRays,
}

/// The scene's fields and clipmap.
pub(crate) struct PhotonScene {
    fields: BTreeMap<AssetRef, MeshSdf>,
    atlas: SdfAtlas,
    /// The atlas no longer holds every field.
    repack: bool,
    clipmap: GpuClipmap,
    /// What was drawn last frame, in entity order.
    placed: Vec<(EntityId, Placed)>,
    /// The proxies as acceleration structures, on devices with ray queries (9.5b).
    hardware: Option<(GiScene, SharedScene)>,
    rays: Option<RayScene>,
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
            placed: Vec::new(),
            hardware: device
                .caps()
                .ray_tracing
                .then(|| (GiScene::default(), SharedScene::default())),
            rays: None,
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
    /// near instances that moved, came or went marked, and the dirty bricks rebuilt, unless rays need
    /// none of it (`needed`). `rays`: the radiance cache's scene of the same proxies, if it has one
    /// (else this keeps its own).
    pub(crate) fn prepare(
        &mut self,
        device: &dyn Device,
        (world, kinds): (&RenderWorld, &Kinds),
        eye: Vec3,
        rays: Option<RayScene>,
        needed: Field,
    ) -> Result<Vec<Command>, RenderError> {
        match rays {
            Some(shared) => self.rays = Some(shared),
            None => self.sync_hardware(device, (world, kinds))?,
        }
        self.clipmap.follow(eye);
        if needed == Field::WithoutRays && self.rays.is_some() {
            // Its levels' places alone; what moves meanwhile is found when it is needed again.
            let list = self.clipmap.update(device, self.atlas.refs(), &[], 0)?;
            return Ok(list.commands);
        }
        if self.repack {
            let fields: Vec<&MeshSdf> = self.fields.values().collect();
            self.atlas.set_fields(device, &fields)?;
            self.repack = false;
            // Records moved: every instance is rebuilt.
            self.placed.clear();
        }
        // Each mesh's field and its first record, in the atlas's order.
        let fields: Vec<(&MeshSdf, u32)> = self
            .fields
            .values()
            .enumerate()
            .map(|(k, field)| (field, self.atlas.first_record(k)))
            .collect();
        let places: BTreeMap<&AssetRef, u32> = self.fields.keys().zip(0..).collect();
        let field_of = kinds.each(|k| places.get(&k.mesh).copied());
        let now = by_key::sorted(concordia_core::wide::filter_map(world.draws.len(), |i| {
            let draw = &world.draws[i];
            Some((draw.entity, (field_of[i]?, draw.world)))
        }));
        let changed = by_key::differing(&now, &self.placed);
        let boxes = concordia_core::wide::collect(changed.len(), |i| {
            let (field, world) = *changed[i];
            self.clipmap.world_bounds(&ClipInstance {
                field: fields[field as usize].0,
                first_record: 0,
                world,
            })
        });
        // The bricks near what moved, came or went.
        for (lo, hi) in boxes {
            self.clipmap.mark_changed(lo, hi);
        }
        let instances: Vec<ClipInstance<'_>> = concordia_core::wide::collect(now.len(), |i| {
            let (field, world) = now[i].1;
            let (field, first_record) = fields[field as usize];
            ClipInstance {
                field,
                first_record,
                world,
            }
        });
        let list = self
            .clipmap
            .update(device, self.atlas.refs(), &instances, usize::MAX)?;
        self.placed = now;
        Ok(list.commands)
    }

    /// The proxies' top level, rebuilt as instances change (with ray queries).
    fn sync_hardware(
        &mut self,
        device: &dyn Device,
        (world, kinds): (&RenderWorld, &Kinds),
    ) -> Result<(), RenderError> {
        let Some((proxies, hardware)) = &mut self.hardware else {
            return Ok(());
        };
        proxies.place(world, kinds, Walk::on(device), &[]);
        self.rays = match proxies.accel().instances().is_empty() {
            true => None,
            false => hardware.sync(device, proxies)?.rays(),
        };
        Ok(())
    }

    /// The proxies' top level's bindless index (with ray queries, once something is placed).
    pub(crate) fn rays(&self) -> Option<RayScene> {
        self.rays
    }

    /// The draws of `world` its own ray queries see, by instance (none without them).
    pub(crate) fn traced(&self, world: &RenderWorld, kinds: &Kinds) -> Vec<u32> {
        let own = self.hardware.as_ref().filter(|_| self.rays.is_some());
        own.map_or_else(Vec::new, |(proxies, _)| proxies.placed_draws(world, kinds))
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
