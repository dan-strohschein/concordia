//! What a Vulkan probe saw, and the capabilities that follow from it (pure, so it builds and is
//! tested on every OS, including from fixtures of devices we don't have).

use concordia_rhi::{Backend, RhiCaps, SampleCount, TimestampGranularity};
use serde::{Deserialize, Serialize};

/// Bindless table capacity this backend allocates (textures and buffers each), as on Metal.
pub const BINDLESS_CAPACITY: u32 = 16_384;

/// `VkPhysicalDeviceType`, as the probe reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeviceType {
    /// A discrete GPU.
    Discrete,
    /// A GPU in the same package as the CPU.
    Integrated,
    /// A virtualized GPU.
    Virtual,
    /// Software rendering on the CPU (lavapipe, SwiftShader).
    Cpu,
    /// Anything else.
    Other,
}

impl DeviceType {
    /// Selection preference, best first: discrete, integrated, virtual, CPU, other.
    pub fn rank(self) -> u8 {
        match self {
            Self::Discrete => 0,
            Self::Integrated => 1,
            Self::Virtual => 2,
            Self::Cpu => 3,
            Self::Other => 4,
        }
    }
}

/// The Vulkan 1.3 features the backend needs (ADR-0088), each `true` if present.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Features {
    /// `dynamicRendering`.
    pub dynamic_rendering: bool,
    /// `synchronization2`.
    pub synchronization2: bool,
    /// `timelineSemaphore`.
    pub timeline_semaphore: bool,
    /// `bufferDeviceAddress`.
    pub buffer_device_address: bool,
    /// `descriptorBindingPartiallyBound`.
    pub descriptor_binding_partially_bound: bool,
    /// `descriptorBindingSampledImageUpdateAfterBind`.
    pub descriptor_binding_sampled_image_update_after_bind: bool,
    /// `descriptorBindingStorageImageUpdateAfterBind`.
    pub descriptor_binding_storage_image_update_after_bind: bool,
    /// `descriptorBindingUpdateUnusedWhilePending`.
    pub descriptor_binding_update_unused_while_pending: bool,
    /// `shaderStorageImageReadWithoutFormat`.
    pub shader_storage_image_read_without_format: bool,
    /// `shaderStorageImageWriteWithoutFormat`.
    pub shader_storage_image_write_without_format: bool,
    /// `shaderInt64` (buffer pointers).
    pub shader_int64: bool,
    /// `shaderDrawParameters` (Slang's `SV_VertexID` declares `DrawParameters`).
    pub shader_draw_parameters: bool,
    /// `samplerAnisotropy` (optional: without it `LinearRepeat` is not anisotropic).
    pub sampler_anisotropy: bool,
    /// `shaderSampledImageArrayNonUniformIndexing` (per-pixel bindless texture indices).
    pub shader_sampled_image_array_non_uniform_indexing: bool,
    /// `shaderStorageImageArrayNonUniformIndexing`.
    pub shader_storage_image_array_non_uniform_indexing: bool,
    /// `independentBlend` (per-target write masks; absent in records made before 4.3b2).
    #[serde(default)]
    pub independent_blend: bool,
    /// `fragmentStoresAndAtomics` (optional; virtual shadow maps, M4 4.7a); false in records made
    /// before 4.7a.
    #[serde(default)]
    pub fragment_stores_and_atomics: bool,
}

impl Features {
    /// The required features this set lacks, by Vulkan name (`samplerAnisotropy` is optional).
    pub fn missing(&self) -> Vec<&'static str> {
        [
            (self.dynamic_rendering, "dynamicRendering"),
            (self.synchronization2, "synchronization2"),
            (self.timeline_semaphore, "timelineSemaphore"),
            (self.buffer_device_address, "bufferDeviceAddress"),
            (
                self.descriptor_binding_partially_bound,
                "descriptorBindingPartiallyBound",
            ),
            (
                self.descriptor_binding_sampled_image_update_after_bind,
                "descriptorBindingSampledImageUpdateAfterBind",
            ),
            (
                self.descriptor_binding_storage_image_update_after_bind,
                "descriptorBindingStorageImageUpdateAfterBind",
            ),
            (
                self.descriptor_binding_update_unused_while_pending,
                "descriptorBindingUpdateUnusedWhilePending",
            ),
            (
                self.shader_storage_image_read_without_format,
                "shaderStorageImageReadWithoutFormat",
            ),
            (
                self.shader_storage_image_write_without_format,
                "shaderStorageImageWriteWithoutFormat",
            ),
            (self.shader_int64, "shaderInt64"),
            (self.shader_draw_parameters, "shaderDrawParameters"),
            (
                self.shader_sampled_image_array_non_uniform_indexing,
                "shaderSampledImageArrayNonUniformIndexing",
            ),
            (
                self.shader_storage_image_array_non_uniform_indexing,
                "shaderStorageImageArrayNonUniformIndexing",
            ),
            (self.independent_blend, "independentBlend"),
        ]
        .into_iter()
        .filter_map(|(present, name)| (!present).then_some(name))
        .collect()
    }
}

/// `VK_EXT_mesh_shader`'s features and limits, as the probe reads them (M4 4.3b).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MeshRecord {
    /// `meshShader`.
    pub mesh_shader: bool,
    /// `taskShader`.
    pub task_shader: bool,
    /// `maxMeshOutputVertices`.
    pub max_output_vertices: u32,
    /// `maxMeshOutputPrimitives`.
    pub max_output_primitives: u32,
    /// `maxTaskPayloadSize`.
    pub max_payload_bytes: u32,
    /// `maxMeshWorkGroupInvocations`.
    pub max_mesh_invocations: u32,
    /// `maxTaskWorkGroupInvocations`.
    pub max_task_invocations: u32,
    /// `maxMeshWorkGroupCount`.
    pub max_mesh_groups: [u32; 3],
    /// `maxMeshWorkGroupTotalCount`.
    pub max_mesh_groups_total: u32,
    /// `maxTaskWorkGroupCount`.
    pub max_task_groups: [u32; 3],
    /// `maxTaskWorkGroupTotalCount`.
    pub max_task_groups_total: u32,
}

impl MeshRecord {
    /// The device takes what the RHI lets a mesh pipeline or draw ask for (the portable limits).
    pub fn meets_portable_limits(&self) -> bool {
        use concordia_rhi::{
            MAX_MESH_PAYLOAD_BYTES, MAX_MESH_STAGE_THREADS, MAX_MESH_TASK_GROUPS,
            MAX_MESH_TASK_GROUPS_TOTAL,
        };
        let groups = |each: [u32; 3], total: u32| {
            each.iter().all(|&g| g >= MAX_MESH_TASK_GROUPS)
                && u64::from(total) >= MAX_MESH_TASK_GROUPS_TOTAL
        };
        self.max_output_vertices > 0
            && self.max_output_primitives > 0
            && self.max_payload_bytes >= MAX_MESH_PAYLOAD_BYTES
            && self.max_mesh_invocations >= MAX_MESH_STAGE_THREADS
            && self.max_task_invocations >= MAX_MESH_STAGE_THREADS
            && groups(self.max_mesh_groups, self.max_mesh_groups_total)
            && groups(self.max_task_groups, self.max_task_groups_total)
    }
}

/// `VK_KHR_acceleration_structure`'s and `VK_KHR_ray_query`'s features and limits (M9 9.0b1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RayRecord {
    /// `accelerationStructure`.
    pub acceleration_structure: bool,
    /// `rayQuery`.
    pub ray_query: bool,
    /// `descriptorBindingAccelerationStructureUpdateAfterBind` (set 3 is update-after-bind).
    pub acceleration_structure_update_after_bind: bool,
    /// `minAccelerationStructureScratchOffsetAlignment`.
    pub min_scratch_offset_alignment: u32,
}

/// The device extensions ray queries need.
pub const RAY_EXTENSIONS: [&std::ffi::CStr; 3] = [
    c"VK_KHR_acceleration_structure",
    c"VK_KHR_deferred_host_operations",
    c"VK_KHR_ray_query",
];

/// `extensions` (as recorded) has every one of [`RAY_EXTENSIONS`].
pub fn has_ray_extensions(extensions: &[String]) -> bool {
    RAY_EXTENSIONS
        .iter()
        .all(|name| extensions.iter().any(|e| e.as_bytes() == name.to_bytes()))
}

impl RayRecord {
    /// Every feature ray queries need is present.
    pub fn complete(&self) -> bool {
        self.acceleration_structure
            && self.ray_query
            && self.acceleration_structure_update_after_bind
    }
}

/// One `VkResolveModeFlagBits` mode, as the probe reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResolveMode {
    /// `SAMPLE_ZERO`.
    SampleZero,
    /// `AVERAGE`.
    Average,
    /// `MIN`.
    Min,
    /// `MAX`.
    Max,
}

/// The raw facts a Vulkan probe reads from a physical device.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProbeRecord {
    /// `deviceName`.
    pub device_name: String,
    /// `deviceType`.
    pub device_type: DeviceType,
    /// `apiVersion` as `major.minor.patch`.
    pub api_version: [u32; 3],
    /// Every memory heap is device-local and some host-visible type is device-local.
    pub unified_memory: bool,
    /// The required (and optional) features.
    pub features: Features,
    /// Color MSAA counts both color and depth framebuffers support, ascending.
    pub msaa_sample_counts: Vec<SampleCount>,
    /// `maxBufferSize` (maintenance4).
    pub max_buffer_bytes: u64,
    /// `maxDescriptorSetUpdateAfterBindSampledImages`.
    pub max_update_after_bind_sampled_images: u32,
    /// `maxDescriptorSetUpdateAfterBindStorageImages`.
    pub max_update_after_bind_storage_images: u32,
    /// `maxPerStageDescriptorUpdateAfterBindSampledImages`.
    pub max_per_stage_update_after_bind_sampled_images: u32,
    /// `maxPerStageDescriptorUpdateAfterBindStorageImages`.
    pub max_per_stage_update_after_bind_storage_images: u32,
    /// Some queue family supports graphics and compute.
    pub graphics_compute_queue: bool,
    /// `timestampValidBits` of the chosen graphics queue (0: no timestamps).
    pub queue_timestamp_valid_bits: u32,
    /// `timestampPeriod` in nanoseconds per tick.
    pub timestamp_period_ns: f32,
    /// Device extensions of interest present (`VK_EXT_mesh_shader`, [`RAY_EXTENSIONS`],
    /// `VK_KHR_portability_subset`, `VK_KHR_swapchain`), sorted.
    pub extensions: Vec<String>,
    /// The instance's surface extensions (`VK_KHR_surface` and the platform ones), sorted; empty
    /// in records made before 4.1v(b).
    #[serde(default)]
    pub surface_extensions: Vec<String>,
    /// Mesh-shader features and limits when `VK_EXT_mesh_shader` is present; `None` without it
    /// and in records made before 4.3b.
    #[serde(default)]
    pub mesh: Option<MeshRecord>,
    /// `supportedDepthResolveModes`, ascending; empty in records made before 4.4b.
    #[serde(default)]
    pub depth_resolve_modes: Vec<ResolveMode>,
    /// The smaller of `maxFramebufferWidth` and `maxFramebufferHeight`; 0 in records made before
    /// 4.7a.
    #[serde(default)]
    pub max_framebuffer_extent: u32,
    /// `maxImageDimension3D`; 0 in records made before 9.0b3.
    #[serde(default)]
    pub max_image_dimension_3d: u32,
    /// Ray-query features when [`RAY_EXTENSIONS`] are present; `None` without them and in records
    /// made before 9.0b1.
    #[serde(default)]
    pub ray: Option<RayRecord>,
}

impl ProbeRecord {
    /// Why this device can't run the backend (empty if it can).
    pub fn missing(&self) -> Vec<String> {
        let mut missing = Vec::new();
        if (self.api_version[0], self.api_version[1]) < (1, 3) {
            let [major, minor, _] = self.api_version;
            missing.push(format!("Vulkan 1.3 (the device reports {major}.{minor})"));
        }
        if !self.graphics_compute_queue {
            missing.push("a graphics and compute queue".to_owned());
        }
        missing.extend(self.features.missing().into_iter().map(str::to_owned));
        missing
    }

    /// The device can trace ray queries (extensions and features present).
    pub fn ray_queries(&self) -> bool {
        self.missing().is_empty()
            && has_ray_extensions(&self.extensions)
            && self.ray.is_some_and(|r| r.complete())
    }

    /// 2D textures the bindless table can hold on this device, after the 3D tables' share of the
    /// per-set limits.
    fn bindless_textures(&self) -> u32 {
        self.texture_descriptors()
            .saturating_sub(concordia_rhi::BINDLESS_3D_CAPACITY)
            .min(BINDLESS_CAPACITY)
    }

    /// Image descriptors one set can hold on this device.
    fn texture_descriptors(&self) -> u32 {
        [
            self.max_update_after_bind_sampled_images,
            self.max_update_after_bind_storage_images,
            self.max_per_stage_update_after_bind_sampled_images,
            self.max_per_stage_update_after_bind_storage_images,
        ]
        .into_iter()
        .min()
        .unwrap_or(0)
    }
}

/// The capabilities a device with `record` has on this backend.
pub fn caps_from_record(record: &ProbeRecord) -> RhiCaps {
    let usable = record.missing().is_empty();
    let mesh = record.mesh.filter(|m| {
        usable
            && m.mesh_shader
            && m.meets_portable_limits()
            && record.extensions.iter().any(|e| e == "VK_EXT_mesh_shader")
    });
    let [major, minor, _] = record.api_version;
    let mut feature_sets = vec![format!("vulkan{major}.{minor}")];
    feature_sets.extend(record.extensions.iter().cloned());
    feature_sets.sort();
    RhiCaps {
        backend: Backend::Vulkan,
        device_name: record.device_name.clone(),
        unified_memory: record.unified_memory,
        msaa_sample_counts: record.msaa_sample_counts.clone(),
        bindless: usable && record.bindless_textures() >= BINDLESS_CAPACITY,
        mesh_shaders: mesh.is_some(),
        object_shaders: mesh.is_some_and(|m| m.task_shader),
        ray_tracing: record.ray_queries(),
        hw_ray_tracing: record.ray_queries() && record.device_type != DeviceType::Cpu,
        metalfx_temporal: false,
        depth_resolve_min: usable && record.depth_resolve_modes.contains(&ResolveMode::Min),
        fragment_atomics: usable && record.features.fragment_stores_and_atomics,
        max_texture_3d: match usable {
            true => record
                .max_image_dimension_3d
                .min(concordia_rhi::MAX_TEXTURE_3D_DIM),
            false => 0,
        },
        max_render_extent: if usable {
            record.max_framebuffer_extent
        } else {
            0
        },
        timestamp_granularity: match record.queue_timestamp_valid_bits {
            0 => TimestampGranularity::None,
            _ => TimestampGranularity::DrawBoundary,
        },
        max_mesh_output_vertices: mesh.map_or(0, |m| m.max_output_vertices),
        max_mesh_output_primitives: mesh.map_or(0, |m| m.max_output_primitives),
        max_buffer_bytes: record.max_buffer_bytes,
        max_bindless_textures: record.bindless_textures(),
        max_bindless_buffers: BINDLESS_CAPACITY,
        feature_sets,
    }
}

/// The best usable device among `records` (by [`DeviceType::rank`], then order), or every
/// device's reasons for being unusable.
pub fn choose(records: &[ProbeRecord]) -> Result<usize, String> {
    let usable = records
        .iter()
        .enumerate()
        .filter(|(_, r)| r.missing().is_empty())
        .min_by_key(|(i, r)| (r.device_type.rank(), *i));
    match usable {
        Some((index, _)) => Ok(index),
        None if records.is_empty() => Err("no Vulkan physical devices".into()),
        None => Err(records
            .iter()
            .map(|r| format!("{} lacks {}", r.device_name, r.missing().join(", ")))
            .collect::<Vec<_>>()
            .join("; ")),
    }
}
