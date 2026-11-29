//! A scene's acceleration structures for hardware ray queries (M4 4.8c; shared by probe GI,
//! Photon's hardware tracer and the path tracer, M9 9.0c): a bottom level per mesh and a top
//! level of the placed instances, rebuilt as they change. Behind the `rhi` feature.

use std::num::NonZeroU64;

use concordia_rhi::{
    AccelDesc, AccelInstance, AccelerationStructure, Buffer, BufferDesc, BufferUsage, Device,
    MemoryLocation, RhiError, TriangleGeometry,
};

use crate::Accel;

/// A scene's [`Accel`] as acceleration structures: one bottom level per mesh (its triangles in the
/// software BVH's order, so triangle indices agree) and a top level of the placed instances
/// (instance ids = their indices).
#[derive(Debug, Default)]
pub struct HardwareAccel {
    bottoms: Vec<(AccelerationStructure, Buffer)>,
    top: Option<AccelerationStructure>,
    mesh_version: Option<u64>,
    placed: Vec<(u32, [[f32; 4]; 3])>,
}

impl HardwareAccel {
    /// Rebuilds what changed (the bottom levels when `mesh_version` differs from the last, the top
    /// level when the placements do) and returns the top level's bindless index.
    pub fn sync(
        &mut self,
        device: &dyn Device,
        accel: &Accel,
        mesh_version: u64,
    ) -> Result<u32, RhiError> {
        if self.mesh_version != Some(mesh_version) {
            self.clear(device);
            for (k, mesh) in accel.meshes().iter().enumerate() {
                self.bottoms.push(bottom(device, mesh.triangles(), k)?);
            }
            self.mesh_version = Some(mesh_version);
        }
        let placed: Vec<(u32, [[f32; 4]; 3])> = accel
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
            self.top = Some(device.build_acceleration_structure(
                &AccelDesc::Instances(&instances),
                "scene instances",
            )?);
            self.placed = placed;
        }
        let top = self.top.ok_or_else(|| RhiError::Invalid {
            what: "acceleration structure",
            reason: "the top level wasn't built".into(),
        })?;
        Ok(device.accel_index(top)?.0)
    }

    /// Frees every structure and vertex buffer (the top level first).
    pub fn clear(&mut self, device: &dyn Device) {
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
    triangles: &[crate::Triangle],
    k: usize,
) -> Result<(AccelerationStructure, Buffer), RhiError> {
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
        label: format!("mesh {k}"),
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
    let blas = device.build_acceleration_structure(&AccelDesc::Triangles(&geometry), "mesh")?;
    Ok((blas, buffer))
}

/// Object → world as three rows of a 3 × 4 matrix.
fn rows3x4(m: &concordia_core::math::Mat4) -> [[f32; 4]; 3] {
    let row = |r: usize| [m.x_axis[r], m.y_axis[r], m.z_axis[r], m.w_axis[r]];
    [row(0), row(1), row(2)]
}
