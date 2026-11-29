//! GI's scene on hardware ray tracing (M4 4.8c; shared with Photon's hardware tracer, M9 9.5b):
//! a bottom level per proxy mesh and a top level of the placed instances, rebuilt as they change.

use std::num::NonZeroU64;

use concordia_rhi::{
    AccelDesc, AccelInstance, AccelerationStructure, Buffer, BufferDesc, BufferUsage, Device,
    MemoryLocation, TriangleGeometry,
};

use super::GiScene;
use crate::RenderError;

/// GI's scene as acceleration structures: one bottom level per proxy (its triangles in the
/// software BVH's order, so triangle indices agree) and a top level of the placed instances
/// (instance ids = their indices).
#[derive(Debug, Default)]
pub(crate) struct HardwareScene {
    bottoms: Vec<(AccelerationStructure, Buffer)>,
    top: Option<AccelerationStructure>,
    mesh_version: Option<u64>,
    placed: Vec<(u32, [[f32; 4]; 3])>,
}

impl HardwareScene {
    /// Rebuilds what changed and returns the top level's bindless index.
    pub(crate) fn sync(
        &mut self,
        device: &dyn Device,
        scene: &GiScene,
    ) -> Result<u32, RenderError> {
        if self.mesh_version != Some(scene.mesh_version()) {
            self.clear(device);
            for (k, mesh) in scene.accel().meshes().iter().enumerate() {
                self.bottoms.push(bottom(device, mesh.triangles(), k)?);
            }
            self.mesh_version = Some(scene.mesh_version());
        }
        let placed: Vec<(u32, [[f32; 4]; 3])> = scene
            .accel()
            .instances()
            .iter()
            .map(|i| (i.mesh, rows3x4(&i.world)))
            .collect();
        if self.top.is_none() || placed != self.placed {
            if let Some(top) = self.top.take() {
                device.destroy_acceleration_structure(top);
            }
            let instances: Vec<AccelInstance> = placed
                .iter()
                .enumerate()
                .filter_map(|(k, (mesh, transform))| {
                    self.bottoms
                        .get(*mesh as usize)
                        .map(|(blas, _)| AccelInstance {
                            geometry: *blas,
                            transform: *transform,
                            id: k as u32,
                            mask: 0xff,
                        })
                })
                .collect();
            self.top = Some(
                device
                    .build_acceleration_structure(&AccelDesc::Instances(&instances), "gi scene")?,
            );
            self.placed = placed;
        }
        let top = self
            .top
            .ok_or_else(|| RenderError::Shader("GI's top level wasn't built".into()))?;
        Ok(device.accel_index(top)?.0)
    }

    /// Frees every structure and vertex buffer (the top level first).
    pub(crate) fn clear(&mut self, device: &dyn Device) {
        if let Some(top) = self.top.take() {
            device.destroy_acceleration_structure(top);
        }
        for (blas, buffer) in self.bottoms.drain(..) {
            device.destroy_acceleration_structure(blas);
            device.destroy_buffer(buffer);
        }
        self.placed.clear();
    }
}

/// A bottom level over `triangles` (a GpuOnly copy of their corners).
fn bottom(
    device: &dyn Device,
    triangles: &[concordia_bvh::Triangle],
    k: usize,
) -> Result<(AccelerationStructure, Buffer), RenderError> {
    let bytes: Vec<u8> = triangles
        .iter()
        .flat_map(|t| t.v)
        .flat_map(|v| [v.x, v.y, v.z])
        .flat_map(f32::to_le_bytes)
        .collect();
    let buffer = device.create_buffer(&BufferDesc {
        size: NonZeroU64::new(bytes.len().max(16) as u64).unwrap_or(NonZeroU64::MIN),
        usage: BufferUsage::ACCEL_INPUT | BufferUsage::STORAGE,
        memory: MemoryLocation::Upload,
        label: format!("gi proxy {k}"),
    })?;
    device.write_buffer(buffer, 0, &bytes)?;
    let count = triangles.len().max(1) as u32;
    let geometry = [TriangleGeometry {
        vertices: buffer,
        vertex_offset: 0,
        vertex_stride: 12,
        vertex_count: count * 3,
        indices: None,
        triangle_count: triangles.len() as u32,
    }];
    let blas = device.build_acceleration_structure(&AccelDesc::Triangles(&geometry), "gi proxy")?;
    Ok((blas, buffer))
}

/// Object → world as three rows of a 3 × 4 matrix.
fn rows3x4(m: &concordia_core::math::Mat4) -> [[f32; 4]; 3] {
    let row = |r: usize| [m.x_axis[r], m.y_axis[r], m.z_axis[r], m.w_axis[r]];
    [row(0), row(1), row(2)]
}
