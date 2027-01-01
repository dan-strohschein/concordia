//! GI's scene in GPU memory (M4 4.8a, 4.8c): its hierarchy, its looks and, on devices with ray
//! queries, its acceleration structures. One per scene, shared by every probe volume and tracer
//! over it and written only when the scene changes (M7 7.0d).

use std::sync::{Arc, Mutex, PoisonError};

use concordia_bvh::GpuBvh;
use concordia_rhi::Device;

use super::gpu::{Slot, bytes};
use super::hardware::HardwareScene;
use super::scene::GiScene;
use crate::RenderError;
use crate::frame::row_bytes;

/// The scene's buffers, as `gi.slang` and `bvh.slang` read them.
#[derive(Default)]
pub(crate) struct SceneGpu {
    /// Nodes, leaf order, triangles, meshes and instances.
    bvh: [Slot; 5],
    looks: Slot,
    instance_looks: Slot,
    /// The instance tree's first node and order entry.
    tree: (u32, u32),
    /// The scene as acceleration structures (with ray queries).
    hardware: HardwareScene,
    /// The scene's revision and its meshes' version when last written.
    held: Option<(u64, u64)>,
    refs: SceneRefs,
}

/// Bindless indices of [`SceneGpu`]'s buffers.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct SceneRefs {
    pub bvh: [u32; 5],
    pub looks: u32,
    pub instance_looks: u32,
    pub tree: (u32, u32),
    /// The acceleration structures' top level (with ray queries).
    pub tlas: Option<u32>,
}

/// The scene for ray queries: its top level, and its meshes', triangles' and instances' rows
/// (`bvh_face_normal`: the normal of what a query hit).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RayScene {
    pub tlas: u32,
    pub faces: [u32; 3],
}

impl SceneRefs {
    /// The scene for ray queries, where the device has them.
    pub(crate) fn rays(&self) -> Option<RayScene> {
        let [_, _, triangles, meshes, instances] = self.bvh;
        self.tlas.map(|tlas| RayScene {
            tlas,
            faces: [meshes, triangles, instances],
        })
    }
}

/// A [`SceneGpu`] several users read.
#[derive(Clone, Default)]
pub(crate) struct SharedScene(Arc<Mutex<SceneGpu>>);

impl SharedScene {
    /// Writes what changed in `scene` since the last call; where it is.
    pub(crate) fn sync(
        &self,
        device: &dyn Device,
        scene: &GiScene,
    ) -> Result<SceneRefs, RenderError> {
        let mut held = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        held.sync(device, scene)
    }
}

impl SceneGpu {
    fn sync(&mut self, device: &dyn Device, scene: &GiScene) -> Result<SceneRefs, RenderError> {
        let now = (scene.revision(), scene.mesh_version());
        if self.held == Some(now) {
            return Ok(self.refs);
        }
        let ray_queries = device.caps().ray_tracing;
        // Ray queries walk no tree of ours: with the same meshes only the instances change.
        let same_meshes = self.held.is_some_and(|(_, meshes)| meshes == now.1);
        self.held = None;
        match ray_queries && same_meshes {
            true => {
                let rows = GpuBvh::instance_rows(scene.accel());
                self.bvh[4].write(device, &row_bytes(&rows), "gi bvh instances")?;
            }
            false => self.write_all(device, scene)?,
        }
        self.write_looks(device, scene)?;
        let tlas = match ray_queries {
            true => Some(self.hardware.sync(device, scene)?),
            false => None,
        };
        self.refs = SceneRefs {
            bvh: self.bvh.each_ref().map(Slot::index),
            looks: self.looks.index(),
            instance_looks: self.instance_looks.index(),
            tree: self.tree,
            tlas,
        };
        self.held = Some(now);
        Ok(self.refs)
    }

    /// The whole hierarchy.
    fn write_all(&mut self, device: &dyn Device, scene: &GiScene) -> Result<(), RenderError> {
        let packed = GpuBvh::pack(scene.accel());
        let order: Vec<u8> = packed.order.iter().flat_map(|w| w.to_le_bytes()).collect();
        let parts: [(Vec<u8>, &str); 5] = [
            (row_bytes(&packed.nodes), "gi bvh nodes"),
            (order, "gi bvh order"),
            (row_bytes(&packed.tris), "gi bvh triangles"),
            (row_bytes(&packed.meshes), "gi bvh meshes"),
            (row_bytes(&packed.instances), "gi bvh instances"),
        ];
        for (slot, (data, label)) in self.bvh.iter_mut().zip(parts) {
            slot.write(device, &data, label)?;
        }
        self.tree = (packed.tlas_node, packed.tlas_order);
        Ok(())
    }

    /// Every look, and each instance's.
    fn write_looks(&mut self, device: &dyn Device, scene: &GiScene) -> Result<(), RenderError> {
        let looks: Vec<[f32; 4]> = scene
            .looks()
            .iter()
            .flat_map(|l| {
                [
                    l.albedo.extend(0.0).to_array(),
                    l.emission.extend(0.0).to_array(),
                ]
            })
            .collect();
        self.looks.write(device, &bytes(&looks), "gi looks")?;
        let per: Vec<u8> = scene
            .instance_materials()
            .iter()
            .flat_map(|w| w.to_le_bytes())
            .collect();
        self.instance_looks.write(device, &per, "gi instance looks")
    }
}
