//! Acceleration structures on Vulkan (M9 9.0b1, `VK_KHR_acceleration_structure`): bottom levels
//! over triangles and top levels over instances of them, built synchronously as on Metal, each in a
//! slot of set 3 (`raytracing.slang`'s `g_accels`). The instance custom index is
//! `AccelInstance::id`, so shaders see the same ids as on Metal.

use std::num::NonZeroU64;

use ash::khr::acceleration_structure as khr;
use ash::vk;
use concordia_rhi::{
    AccelDesc, AccelInstance, BufferDesc, BufferUsage, MemoryLocation, RhiError, TriangleGeometry,
};

use crate::convert::error;
use crate::device::Resources;
use crate::resources::{self, Ctx, VkBuffer};

/// A built structure.
pub(crate) struct VkAccel {
    pub raw: vk::AccelerationStructureKHR,
    /// The memory it lives in.
    pub storage: VkBuffer,
    /// What instances reference it by.
    pub address: vk::DeviceAddress,
    /// Its slot in set 3 (top levels only: Vulkan binds no bottom level).
    pub slot: Option<u32>,
    /// A top level (instances can only place bottom levels).
    pub top: bool,
}

/// What one build reads: geometry descriptions and their ranges, plus a top level's instance rows.
pub(crate) struct Plan {
    pub kind: vk::AccelerationStructureTypeKHR,
    pub geometries: Vec<vk::AccelerationStructureGeometryKHR<'static>>,
    pub ranges: Vec<vk::AccelerationStructureBuildRangeInfoKHR>,
    /// A top level's instance rows, freed once the build retires.
    pub instances: Option<VkBuffer>,
}

impl Plan {
    fn counts(&self) -> Vec<u32> {
        self.ranges.iter().map(|r| r.primitive_count).collect()
    }

    fn info(&self) -> vk::AccelerationStructureBuildGeometryInfoKHR<'_> {
        vk::AccelerationStructureBuildGeometryInfoKHR::default()
            .ty(self.kind)
            .flags(vk::BuildAccelerationStructureFlagsKHR::PREFER_FAST_TRACE)
            .mode(vk::BuildAccelerationStructureModeKHR::BUILD)
            .geometries(&self.geometries)
    }
}

/// Plans `desc` (validated by the caller): buffers looked up and checked, a top level's instance
/// rows written to a new upload buffer.
pub(crate) fn plan(
    ctx: &mut Ctx<'_>,
    resources: &Resources,
    desc: &AccelDesc<'_>,
) -> Result<Plan, RhiError> {
    match desc {
        AccelDesc::Triangles(geometry) => triangles(resources, geometry),
        AccelDesc::Instances(instances) => instances_plan(ctx, resources, instances),
    }
}

fn triangles(resources: &Resources, geometry: &[TriangleGeometry]) -> Result<Plan, RhiError> {
    let mut geometries = Vec::with_capacity(geometry.len());
    let mut ranges = Vec::with_capacity(geometry.len());
    for (k, g) in geometry.iter().enumerate() {
        let vertices = input_buffer(resources, g.vertices, k, "vertices")?;
        check_input(
            &vertices.desc,
            g.vertex_bytes_end(),
            &format!("geometry {k}: vertices"),
        )?;
        let mut data = vk::AccelerationStructureGeometryTrianglesDataKHR::default()
            .vertex_format(vk::Format::R32G32B32_SFLOAT)
            .vertex_data(vk::DeviceOrHostAddressConstKHR {
                device_address: vertices.address + g.vertex_offset,
            })
            .vertex_stride(g.vertex_stride)
            .max_vertex(g.vertex_count - 1)
            .index_type(vk::IndexType::NONE_KHR);
        if let (Some((buffer, offset)), Some(end)) = (g.indices, g.index_bytes_end()) {
            let indices = input_buffer(resources, buffer, k, "indices")?;
            check_input(&indices.desc, end, &format!("geometry {k}: indices"))?;
            data = data.index_type(vk::IndexType::UINT32).index_data(
                vk::DeviceOrHostAddressConstKHR {
                    device_address: indices.address + offset,
                },
            );
        }
        geometries.push(
            vk::AccelerationStructureGeometryKHR::default()
                .geometry_type(vk::GeometryTypeKHR::TRIANGLES)
                .geometry(vk::AccelerationStructureGeometryDataKHR { triangles: data })
                .flags(vk::GeometryFlagsKHR::OPAQUE),
        );
        ranges.push(
            vk::AccelerationStructureBuildRangeInfoKHR::default().primitive_count(g.triangle_count),
        );
    }
    Ok(Plan {
        kind: vk::AccelerationStructureTypeKHR::BOTTOM_LEVEL,
        geometries,
        ranges,
        instances: None,
    })
}

fn input_buffer<'r>(
    resources: &'r Resources,
    buffer: concordia_rhi::Buffer,
    k: usize,
    what: &str,
) -> Result<&'r VkBuffer, RhiError> {
    resources.buffer(buffer).map_err(|_| {
        invalid(format!(
            "geometry {k}: the {what} buffer is destroyed or unknown"
        ))
    })
}

fn instances_plan(
    ctx: &mut Ctx<'_>,
    resources: &Resources,
    instances: &[AccelInstance],
) -> Result<Plan, RhiError> {
    let mut rows = Vec::with_capacity(instances.len());
    for (k, i) in instances.iter().enumerate() {
        let bottom = resources.accel(i.geometry).map_err(|_| {
            invalid(format!(
                "instance {k} names a destroyed or unknown structure"
            ))
        })?;
        if bottom.top {
            return Err(invalid(format!("instance {k} names a top level")));
        }
        rows.push(instance_row(i, bottom.address));
    }
    let bytes = std::mem::size_of_val(rows.as_slice()).max(64) as u64;
    let desc = BufferDesc {
        size: NonZeroU64::new(bytes).unwrap_or(NonZeroU64::MIN),
        usage: BufferUsage::ACCEL_INPUT,
        memory: MemoryLocation::Upload,
        label: "instance rows".into(),
    };
    let mut buffer = resources::create_buffer(ctx, &desc, true)?;
    match buffer.mapped() {
        Ok(mapped) => {
            // SAFETY: the rows are plain data (`repr(C)` Vulkan structs) and the mapping holds at
            // least their size.
            let src = unsafe {
                std::slice::from_raw_parts(
                    rows.as_ptr().cast::<u8>(),
                    std::mem::size_of_val(rows.as_slice()),
                )
            };
            mapped[..src.len()].copy_from_slice(src);
        }
        Err(e) => {
            resources::free(ctx, resources::Dead::Buffer(buffer));
            return Err(e);
        }
    }
    let data = vk::AccelerationStructureGeometryInstancesDataKHR::default().data(
        vk::DeviceOrHostAddressConstKHR {
            device_address: buffer.address,
        },
    );
    let count = u32::try_from(rows.len()).map_err(|_| invalid("too many instances".into()))?;
    Ok(Plan {
        kind: vk::AccelerationStructureTypeKHR::TOP_LEVEL,
        geometries: vec![
            vk::AccelerationStructureGeometryKHR::default()
                .geometry_type(vk::GeometryTypeKHR::INSTANCES)
                .geometry(vk::AccelerationStructureGeometryDataKHR { instances: data }),
        ],
        ranges: vec![vk::AccelerationStructureBuildRangeInfoKHR::default().primitive_count(count)],
        instances: Some(buffer),
    })
}

/// One instance row: the transform's rows, `id` as the custom index, opaque as on Metal.
pub(crate) fn instance_row(
    i: &AccelInstance,
    bottom: vk::DeviceAddress,
) -> vk::AccelerationStructureInstanceKHR {
    let mut matrix = [0.0f32; 12];
    for (row, values) in i.transform.iter().enumerate() {
        matrix[row * 4..row * 4 + 4].copy_from_slice(values);
    }
    vk::AccelerationStructureInstanceKHR {
        transform: vk::TransformMatrixKHR { matrix },
        instance_custom_index_and_mask: vk::Packed24_8::new(i.id, i.mask),
        instance_shader_binding_table_record_offset_and_flags: vk::Packed24_8::new(
            0,
            vk::GeometryInstanceFlagsKHR::FORCE_OPAQUE.as_raw() as u8,
        ),
        acceleration_structure_reference: vk::AccelerationStructureReferenceKHR {
            device_handle: bottom,
        },
    }
}

/// A build input must have `ACCEL_INPUT` and hold `needed` bytes.
pub(crate) fn check_input(desc: &BufferDesc, needed: u64, what: &str) -> Result<(), RhiError> {
    if !desc.usage.contains(BufferUsage::ACCEL_INPUT) {
        return Err(invalid(format!(
            "{what}: {:?} was not created with BufferUsage::ACCEL_INPUT",
            desc.label
        )));
    }
    if needed > desc.size.get() {
        return Err(invalid(format!(
            "{what}: {needed} bytes are read, the buffer holds {}",
            desc.size
        )));
    }
    Ok(())
}

/// `value` rounded up to a multiple of `align` (0 or 1: unchanged).
pub(crate) fn align_up(value: u64, align: u64) -> u64 {
    match align {
        0 | 1 => value,
        a => value.div_ceil(a) * a,
    }
}

/// The structure `plan` needs, created (not yet built), and its scratch buffer.
pub(crate) fn allocate(
    ctx: &mut Ctx<'_>,
    fns: &khr::Device,
    plan: &Plan,
    label: &str,
    scratch_align: u64,
) -> Result<(VkAccel, VkBuffer), RhiError> {
    let mut sizes = vk::AccelerationStructureBuildSizesInfoKHR::default();
    // SAFETY: the info and counts describe the plan's geometry; `sizes` is writable.
    unsafe {
        fns.get_acceleration_structure_build_sizes(
            vk::AccelerationStructureBuildTypeKHR::DEVICE,
            &plan.info(),
            &plan.counts(),
            &mut sizes,
        );
    }
    let storage = resources::create_buffer_with(
        ctx,
        &gpu_buffer(sizes.acceleration_structure_size, label),
        vk::BufferUsageFlags::ACCELERATION_STRUCTURE_STORAGE_KHR
            | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS,
    )?;
    let info = vk::AccelerationStructureCreateInfoKHR::default()
        .buffer(storage.raw)
        .size(sizes.acceleration_structure_size)
        .ty(plan.kind);
    // SAFETY: the buffer is live, has storage usage and holds `size` bytes.
    let raw = match unsafe { fns.create_acceleration_structure(&info, None) } {
        Ok(raw) => raw,
        Err(e) => {
            resources::free(ctx, resources::Dead::Buffer(storage));
            return Err(error("vkCreateAccelerationStructureKHR", e));
        }
    };
    let scratch = resources::create_buffer_with(
        ctx,
        &gpu_buffer(sizes.build_scratch_size + scratch_align, "build scratch"),
        vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS,
    );
    let scratch = match scratch {
        Ok(s) => s,
        Err(e) => {
            // SAFETY: the structure was never used.
            unsafe { fns.destroy_acceleration_structure(raw, None) };
            resources::free(ctx, resources::Dead::Buffer(storage));
            return Err(e);
        }
    };
    let address_info =
        vk::AccelerationStructureDeviceAddressInfoKHR::default().acceleration_structure(raw);
    // SAFETY: the structure is live.
    let address = unsafe { fns.get_acceleration_structure_device_address(&address_info) };
    let accel = VkAccel {
        raw,
        storage,
        address,
        slot: None,
        top: plan.kind == vk::AccelerationStructureTypeKHR::TOP_LEVEL,
    };
    Ok((accel, scratch))
}

fn gpu_buffer(size: u64, label: &str) -> BufferDesc {
    BufferDesc {
        size: NonZeroU64::new(size).unwrap_or(NonZeroU64::MIN),
        usage: BufferUsage::empty(),
        memory: MemoryLocation::GpuOnly,
        label: label.into(),
    }
}

/// Records the build of `accel` from `plan`, after every earlier write and before any later read.
pub(crate) fn record_build(
    device: &ash::Device,
    fns: &khr::Device,
    cb: vk::CommandBuffer,
    (plan, accel, scratch): (&Plan, &VkAccel, &VkBuffer),
    scratch_align: u64,
) {
    let before = [vk::MemoryBarrier2::default()
        .src_stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)
        .src_access_mask(vk::AccessFlags2::MEMORY_WRITE)
        .dst_stage_mask(vk::PipelineStageFlags2::ACCELERATION_STRUCTURE_BUILD_KHR)
        .dst_access_mask(
            vk::AccessFlags2::ACCELERATION_STRUCTURE_READ_KHR | vk::AccessFlags2::SHADER_READ,
        )];
    let after = [vk::MemoryBarrier2::default()
        .src_stage_mask(vk::PipelineStageFlags2::ACCELERATION_STRUCTURE_BUILD_KHR)
        .src_access_mask(vk::AccessFlags2::ACCELERATION_STRUCTURE_WRITE_KHR)
        .dst_stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)
        .dst_access_mask(vk::AccessFlags2::MEMORY_READ)];
    let info = plan
        .info()
        .dst_acceleration_structure(accel.raw)
        .scratch_data(vk::DeviceOrHostAddressKHR {
            device_address: align_up(scratch.address, scratch_align),
        });
    let ranges: &[vk::AccelerationStructureBuildRangeInfoKHR] = &plan.ranges;
    // SAFETY: `cb` is recording outside a render pass; the structure, scratch and inputs are live
    // and stay so until the build retires; one range per geometry.
    unsafe {
        device.cmd_pipeline_barrier2(cb, &vk::DependencyInfo::default().memory_barriers(&before));
        fns.cmd_build_acceleration_structures(cb, &[info], &[ranges]);
        device.cmd_pipeline_barrier2(cb, &vk::DependencyInfo::default().memory_barriers(&after));
    }
}

/// Destroys `accel`'s structure (the GPU has finished with it) and returns its memory to free.
pub(crate) fn destroy(fns: &khr::Device, accel: VkAccel) -> VkBuffer {
    // SAFETY: retired: no pending submission uses the structure.
    unsafe { fns.destroy_acceleration_structure(accel.raw, None) };
    accel.storage
}

fn invalid(reason: String) -> RhiError {
    RhiError::Invalid {
        what: "acceleration structure desc",
        reason,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use concordia_rhi::{AccelInstance, AccelerationStructure, BufferDesc, BufferUsage};

    #[test]
    fn instance_rows_keep_ids_masks_and_row_major_transforms() {
        let instance = AccelInstance {
            geometry: AccelerationStructure::from_raw(0, 0),
            transform: [
                [1.0, 2.0, 3.0, 4.0],
                [5.0, 6.0, 7.0, 8.0],
                [9.0, 10.0, 11.0, 12.0],
            ],
            id: 0x00ab_cdef,
            mask: 0x0f,
        };
        let row = instance_row(&instance, 0x1234_0000);
        assert_eq!(
            row.transform.matrix,
            [
                1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0, 11.0, 12.0
            ]
        );
        assert_eq!(row.instance_custom_index_and_mask.low_24(), 0x00ab_cdef);
        assert_eq!(row.instance_custom_index_and_mask.high_8(), 0x0f);
        let flags = row
            .instance_shader_binding_table_record_offset_and_flags
            .high_8();
        assert_eq!(
            u32::from(flags),
            vk::GeometryInstanceFlagsKHR::FORCE_OPAQUE.as_raw(),
            "opaque, as Metal's instances"
        );
        // SAFETY: the union was written as a device address.
        let handle = unsafe { row.acceleration_structure_reference.device_handle };
        assert_eq!(handle, 0x1234_0000);
    }

    fn input(size: u64, usage: BufferUsage) -> BufferDesc {
        BufferDesc {
            size: std::num::NonZeroU64::new(size).unwrap(),
            usage,
            memory: concordia_rhi::MemoryLocation::Upload,
            label: "input".into(),
        }
    }

    #[test]
    fn build_inputs_need_the_usage_and_the_bytes() {
        let usage = BufferUsage::ACCEL_INPUT;
        assert!(check_input(&input(72, usage), 72, "geometry 0: vertices").is_ok());
        let short = check_input(&input(71, usage), 72, "geometry 0: vertices").unwrap_err();
        assert!(short.to_string().contains("72 bytes"), "{short}");
        let plain = check_input(&input(72, BufferUsage::STORAGE), 72, "geometry 0: vertices");
        assert!(
            plain.unwrap_err().to_string().contains("ACCEL_INPUT"),
            "a buffer without the usage is refused"
        );
    }

    #[test]
    fn scratch_addresses_are_aligned_up() {
        assert_eq!(align_up(0x1001, 128), 0x1080);
        assert_eq!(align_up(0x1080, 128), 0x1080);
        assert_eq!(align_up(7, 0), 7, "no alignment");
    }
}
