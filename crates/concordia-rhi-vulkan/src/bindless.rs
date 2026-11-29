//! The bindless tables (ADR-0088): set 0 a storage buffer of buffer addresses, set 1 sampled images
//! and the static samplers (binding 2: sampled 3D images; M9 9.0b3), set 2 storage images
//! (binding 1: storage 3D images), and set 3 acceleration structures when ray queries are enabled
//! (M9 9.0b1); one pipeline layout with 128 bytes of push constants.

use ash::vk;
use concordia_rhi::{
    ACCEL_CAPACITY, BINDLESS_3D_CAPACITY, MAX_PUSH_CONSTANTS, RhiError, StaticSampler,
    TextureDimension,
};
use gpu_allocator::vulkan::Allocator;

use crate::convert::{self, error};
use crate::record::BINDLESS_CAPACITY;
use crate::resources::{self, Ctx, VkBuffer};

/// The stages that read the tables and push constants: every stage the device has (the object and
/// mesh stages only with `VK_EXT_mesh_shader` enabled, `task` with its task shaders).
pub(crate) fn stages(mesh: bool, task: bool) -> vk::ShaderStageFlags {
    let base = vk::ShaderStageFlags::VERTEX
        | vk::ShaderStageFlags::FRAGMENT
        | vk::ShaderStageFlags::COMPUTE;
    match (mesh, task) {
        (false, _) => base,
        (true, false) => base | vk::ShaderStageFlags::MESH_EXT,
        (true, true) => base | vk::ShaderStageFlags::MESH_EXT | vk::ShaderStageFlags::TASK_EXT,
    }
}

/// Free slots in one table.
#[derive(Debug)]
pub(crate) struct Indices {
    next: u32,
    free: Vec<u32>,
    capacity: u32,
}

impl Default for Indices {
    fn default() -> Self {
        Self::with_capacity(BINDLESS_CAPACITY)
    }
}

impl Indices {
    /// A table of `capacity` slots.
    pub fn with_capacity(capacity: u32) -> Self {
        Self {
            next: 0,
            free: Vec::new(),
            capacity,
        }
    }

    /// A free slot, or `None` when all are taken.
    pub fn take(&mut self) -> Option<u32> {
        self.free.pop().or_else(|| {
            (self.next < self.capacity).then(|| {
                self.next += 1;
                self.next - 1
            })
        })
    }

    /// Returns a slot (once the GPU has finished with it).
    pub fn give_back(&mut self, index: u32) {
        debug_assert!(index < self.next && !self.free.contains(&index));
        self.free.push(index);
    }
}

/// The device's bindless tables.
pub(crate) struct Bindless {
    /// Sets 0–2, and 3 with ray queries.
    pub layouts: Vec<vk::DescriptorSetLayout>,
    pub pool: vk::DescriptorPool,
    pub sets: Vec<vk::DescriptorSet>,
    pub pipeline_layout: vk::PipelineLayout,
    /// The stages of the layout's tables and push-constant range.
    pub stages: vk::ShaderStageFlags,
    pub samplers: Vec<vk::Sampler>,
    /// `BINDLESS_CAPACITY` device addresses (set 0, binding 0).
    pub addresses: VkBuffer,
    pub buffer_slots: Indices,
    /// 2D texture slots (sets 1 and 2, binding 0).
    pub texture_slots: Indices,
    /// 3D texture slots (set 1 binding 2, set 2 binding 1).
    pub volume_slots: Indices,
    /// Set 3's [`ACCEL_CAPACITY`] slots (unused without ray queries).
    pub accel_slots: Indices,
    /// The fallback textures' views for 2D and 3D slots, shown by every empty texture slot: an
    /// unwritten or freed descriptor is undefined to read, whereas Metal reads nil entries as zero.
    pub empty: Option<Fallbacks>,
}

/// Views of the fallback textures empty slots show.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Fallbacks {
    /// The 1 × 1 texture's (sampled, storage) views.
    pub flat: (vk::ImageView, vk::ImageView),
    /// The 1 × 1 × 1 volume's (sampled, storage) views.
    pub volume: (vk::ImageView, vk::ImageView),
}

/// Where a dimension's textures live: their slots' capacity, and their binding in sets 1 and 2.
fn place(dimension: TextureDimension) -> (u32, u32, u32) {
    match dimension {
        TextureDimension::D2 => (BINDLESS_CAPACITY, 0, 0),
        TextureDimension::D3 => (BINDLESS_3D_CAPACITY, 2, 1),
    }
}

impl Bindless {
    /// Creates the tables (`anisotropy`: the device's sampler anisotropy feature; `stages`: see
    /// [`stages`]; `accels`: add set 3, for a device with ray queries enabled).
    pub fn new(
        device: &ash::Device,
        allocator: &mut Allocator,
        anisotropy: bool,
        stages: vk::ShaderStageFlags,
        accels: bool,
    ) -> Result<Self, RhiError> {
        let mut made = Partial::new(device, stages, accels);
        let result = made.build(allocator, anisotropy);
        match result {
            Ok(tables) => Ok(tables),
            Err(e) => {
                made.destroy();
                Err(e)
            }
        }
    }

    /// Points buffer slot `index` at `address` (0 clears it).
    pub fn write_address(&mut self, index: u32, address: vk::DeviceAddress) {
        if let Ok(bytes) = self.addresses.mapped() {
            let at = index as usize * 8;
            if let Some(slot) = bytes.get_mut(at..at + 8) {
                slot.copy_from_slice(&address.to_le_bytes());
            }
        }
    }

    /// Points set 3's slot `index` at `accel` (the slot is not in use by pending work).
    pub fn write_accel(
        &self,
        device: &ash::Device,
        index: u32,
        accel: vk::AccelerationStructureKHR,
    ) {
        let Some(&set) = self.sets.get(3) else {
            return;
        };
        let accels = [accel];
        let mut info = vk::WriteDescriptorSetAccelerationStructureKHR::default()
            .acceleration_structures(&accels);
        let write = vk::WriteDescriptorSet::default()
            .dst_set(set)
            .dst_binding(0)
            .dst_array_element(index)
            .descriptor_type(vk::DescriptorType::ACCELERATION_STRUCTURE_KHR)
            .descriptor_count(1)
            .push_next(&mut info);
        // SAFETY: set 3 is update-after-bind and partially bound; slot `index` is unused by pending
        // submissions (reused only after retirement) and the structure is live.
        unsafe { device.update_descriptor_sets(&[write], &[]) };
    }

    /// A free slot for a texture of `dimension`.
    pub fn take_texture(&mut self, dimension: TextureDimension) -> Option<u32> {
        self.slots(dimension).take()
    }

    /// Returns a texture slot of `dimension` (once the GPU has finished with it), pointing it back
    /// at the fallback texture.
    pub fn free_texture(&mut self, device: &ash::Device, dimension: TextureDimension, index: u32) {
        self.write_texture(device, (dimension, index), None, None);
        self.slots(dimension).give_back(index);
    }

    fn slots(&mut self, dimension: TextureDimension) -> &mut Indices {
        match dimension {
            TextureDimension::D2 => &mut self.texture_slots,
            TextureDimension::D3 => &mut self.volume_slots,
        }
    }

    /// Makes the fallback textures' views (in `General`) what every empty slot shows, and points
    /// every slot at them.
    pub fn fill_empty(&mut self, device: &ash::Device, fallbacks: Fallbacks) {
        self.empty = Some(fallbacks);
        let general = |view| {
            vk::DescriptorImageInfo::default()
                .image_view(view)
                .image_layout(vk::ImageLayout::GENERAL)
        };
        let fill = |(sampled, storage): (vk::ImageView, vk::ImageView), dimension| {
            let (capacity, _, _) = place(dimension);
            (
                vec![general(sampled); capacity as usize],
                vec![general(storage); capacity as usize],
            )
        };
        let (flat_sampled, flat_storage) = fill(fallbacks.flat, TextureDimension::D2);
        let (volume_sampled, volume_storage) = fill(fallbacks.volume, TextureDimension::D3);
        let (_, sampled_3d, storage_3d) = place(TextureDimension::D3);
        let writes = [
            image_write(
                self.sets[1],
                (0, 0),
                vk::DescriptorType::SAMPLED_IMAGE,
                &flat_sampled,
            ),
            image_write(
                self.sets[2],
                (0, 0),
                vk::DescriptorType::STORAGE_IMAGE,
                &flat_storage,
            ),
            image_write(
                self.sets[1],
                (sampled_3d, 0),
                vk::DescriptorType::SAMPLED_IMAGE,
                &volume_sampled,
            ),
            image_write(
                self.sets[2],
                (storage_3d, 0),
                vk::DescriptorType::STORAGE_IMAGE,
                &volume_storage,
            ),
        ];
        // SAFETY: the sets are unused (the device is opening), the views are live, and each write
        // covers its binding's elements.
        unsafe { device.update_descriptor_sets(&writes, &[]) };
    }

    /// Points slot `index` of `dimension`'s tables at `sampled` (set 1) and/or `storage` (set 2)
    /// views; a set given no view shows the fallback texture.
    pub fn write_texture(
        &self,
        device: &ash::Device,
        (dimension, index): (TextureDimension, u32),
        sampled: Option<(vk::ImageView, vk::ImageLayout)>,
        storage: Option<vk::ImageView>,
    ) {
        let info = |(view, layout): (vk::ImageView, vk::ImageLayout)| {
            [vk::DescriptorImageInfo::default()
                .image_view(view)
                .image_layout(layout)]
        };
        let general = vk::ImageLayout::GENERAL;
        let (_, sampled_binding, storage_binding) = place(dimension);
        let (empty_sampled, empty_storage) = self
            .empty
            .map(|f| match dimension {
                TextureDimension::D2 => f.flat,
                TextureDimension::D3 => f.volume,
            })
            .unzip();
        let sampled_info = sampled.or(empty_sampled.map(|v| (v, general))).map(info);
        let storage_info = storage.or(empty_storage).map(|v| info((v, general)));
        let mut writes = Vec::new();
        if let Some(info) = &sampled_info {
            writes.push(image_write(
                self.sets[1],
                (sampled_binding, index),
                vk::DescriptorType::SAMPLED_IMAGE,
                info,
            ));
        }
        if let Some(info) = &storage_info {
            writes.push(image_write(
                self.sets[2],
                (storage_binding, index),
                vk::DescriptorType::STORAGE_IMAGE,
                info,
            ));
        }
        if writes.is_empty() {
            return;
        }
        // SAFETY: the sets are update-after-bind and partially bound, and slot `index` is not used
        // by any pending submission (slots are reused only after retirement); the views are live.
        unsafe { device.update_descriptor_sets(&writes, &[]) };
    }

    /// Destroys the tables (the GPU must be idle).
    pub fn destroy(self, device: &ash::Device, allocator: &mut Allocator) {
        let mut made = Partial {
            device,
            stages: self.stages,
            accels: self.sets.len() > 3,
            layouts: self.layouts,
            pool: self.pool,
            pipeline_layout: self.pipeline_layout,
            samplers: self.samplers,
        };
        made.destroy();
        resources::free(
            &mut Ctx { device, allocator },
            resources::Dead::Buffer(self.addresses),
        );
    }
}

/// A write of `info.len()` image descriptors into `binding` from element `index`.
fn image_write<'a>(
    set: vk::DescriptorSet,
    (binding, index): (u32, u32),
    kind: vk::DescriptorType,
    info: &'a [vk::DescriptorImageInfo],
) -> vk::WriteDescriptorSet<'a> {
    vk::WriteDescriptorSet::default()
        .dst_set(set)
        .dst_binding(binding)
        .dst_array_element(index)
        .descriptor_type(kind)
        .image_info(info)
}

/// Objects created so far, so a failed build can undo them.
struct Partial<'d> {
    device: &'d ash::Device,
    stages: vk::ShaderStageFlags,
    accels: bool,
    layouts: Vec<vk::DescriptorSetLayout>,
    pool: vk::DescriptorPool,
    pipeline_layout: vk::PipelineLayout,
    samplers: Vec<vk::Sampler>,
}

impl<'d> Partial<'d> {
    fn new(device: &'d ash::Device, stages: vk::ShaderStageFlags, accels: bool) -> Self {
        Self {
            device,
            stages,
            accels,
            layouts: Vec::new(),
            pool: vk::DescriptorPool::null(),
            pipeline_layout: vk::PipelineLayout::null(),
            samplers: Vec::new(),
        }
    }

    fn build(&mut self, allocator: &mut Allocator, anisotropy: bool) -> Result<Bindless, RhiError> {
        for s in StaticSampler::ALL {
            // SAFETY: the sampler description is valid (anisotropy only when the feature is on).
            let sampler = unsafe {
                self.device
                    .create_sampler(&convert::sampler(s, anisotropy), None)
            }
            .map_err(|e| error("vkCreateSampler", e))?;
            self.samplers.push(sampler);
        }
        self.layouts.push(self.buffer_layout()?);
        self.layouts.push(self.texture_layout()?);
        self.layouts.push(self.storage_layout()?);
        if self.accels {
            self.layouts.push(self.accel_layout()?);
        }
        self.pipeline_layout = self.create_pipeline_layout()?;
        self.pool = self.create_pool()?;
        let sets = self.allocate_sets()?;
        let mut ctx = Ctx {
            device: self.device,
            allocator,
        };
        let addresses = create_address_table(&mut ctx)?;
        self.point_set0_at(sets[0], &addresses);
        Ok(Bindless {
            layouts: self.layouts.clone(),
            pool: self.pool,
            sets,
            pipeline_layout: self.pipeline_layout,
            stages: self.stages,
            samplers: std::mem::take(&mut self.samplers),
            addresses,
            buffer_slots: Indices::default(),
            texture_slots: Indices::default(),
            volume_slots: Indices::with_capacity(BINDLESS_3D_CAPACITY),
            accel_slots: Indices::with_capacity(ACCEL_CAPACITY),
            empty: None,
        })
    }

    fn set_layout(
        &self,
        bindings: &[vk::DescriptorSetLayoutBinding<'_>],
        flags: &[vk::DescriptorBindingFlags],
        update_after_bind: bool,
    ) -> Result<vk::DescriptorSetLayout, RhiError> {
        let mut binding_flags =
            vk::DescriptorSetLayoutBindingFlagsCreateInfo::default().binding_flags(flags);
        let layout_flags = match update_after_bind {
            true => vk::DescriptorSetLayoutCreateFlags::UPDATE_AFTER_BIND_POOL,
            false => vk::DescriptorSetLayoutCreateFlags::empty(),
        };
        let info = vk::DescriptorSetLayoutCreateInfo::default()
            .flags(layout_flags)
            .bindings(bindings)
            .push_next(&mut binding_flags);
        // SAFETY: `info` and the arrays it points to are valid for the call.
        unsafe { self.device.create_descriptor_set_layout(&info, None) }
            .map_err(|e| error("vkCreateDescriptorSetLayout", e))
    }

    fn buffer_layout(&self) -> Result<vk::DescriptorSetLayout, RhiError> {
        let binding = [vk::DescriptorSetLayoutBinding::default()
            .binding(0)
            .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
            .descriptor_count(1)
            .stage_flags(self.stages)];
        self.set_layout(&binding, &[vk::DescriptorBindingFlags::empty()], false)
    }

    fn texture_layout(&self) -> Result<vk::DescriptorSetLayout, RhiError> {
        let bindings = [
            vk::DescriptorSetLayoutBinding::default()
                .binding(0)
                .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                .descriptor_count(BINDLESS_CAPACITY)
                .stage_flags(self.stages),
            vk::DescriptorSetLayoutBinding::default()
                .binding(1)
                .descriptor_type(vk::DescriptorType::SAMPLER)
                .stage_flags(self.stages)
                .immutable_samplers(&self.samplers),
            vk::DescriptorSetLayoutBinding::default()
                .binding(2)
                .descriptor_type(vk::DescriptorType::SAMPLED_IMAGE)
                .descriptor_count(BINDLESS_3D_CAPACITY)
                .stage_flags(self.stages),
        ];
        self.set_layout(
            &bindings,
            &[
                table_flags(),
                vk::DescriptorBindingFlags::empty(),
                table_flags(),
            ],
            true,
        )
    }

    fn storage_layout(&self) -> Result<vk::DescriptorSetLayout, RhiError> {
        let bindings = [
            vk::DescriptorSetLayoutBinding::default()
                .binding(0)
                .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                .descriptor_count(BINDLESS_CAPACITY)
                .stage_flags(self.stages),
            vk::DescriptorSetLayoutBinding::default()
                .binding(1)
                .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                .descriptor_count(BINDLESS_3D_CAPACITY)
                .stage_flags(self.stages),
        ];
        self.set_layout(&bindings, &[table_flags(), table_flags()], true)
    }

    fn accel_layout(&self) -> Result<vk::DescriptorSetLayout, RhiError> {
        let binding = [vk::DescriptorSetLayoutBinding::default()
            .binding(0)
            .descriptor_type(vk::DescriptorType::ACCELERATION_STRUCTURE_KHR)
            .descriptor_count(ACCEL_CAPACITY)
            .stage_flags(self.stages)];
        self.set_layout(&binding, &[table_flags()], true)
    }

    fn create_pipeline_layout(&self) -> Result<vk::PipelineLayout, RhiError> {
        let push = [vk::PushConstantRange::default()
            .stage_flags(self.stages)
            .offset(0)
            .size(MAX_PUSH_CONSTANTS as u32)];
        let info = vk::PipelineLayoutCreateInfo::default()
            .set_layouts(&self.layouts)
            .push_constant_ranges(&push);
        // SAFETY: the set layouts are live; `info` is valid for the call.
        unsafe { self.device.create_pipeline_layout(&info, None) }
            .map_err(|e| error("vkCreatePipelineLayout", e))
    }

    fn create_pool(&self) -> Result<vk::DescriptorPool, RhiError> {
        let mut sizes = vec![
            vk::DescriptorPoolSize {
                ty: vk::DescriptorType::STORAGE_BUFFER,
                descriptor_count: 1,
            },
            vk::DescriptorPoolSize {
                ty: vk::DescriptorType::SAMPLED_IMAGE,
                descriptor_count: BINDLESS_CAPACITY + BINDLESS_3D_CAPACITY,
            },
            vk::DescriptorPoolSize {
                ty: vk::DescriptorType::SAMPLER,
                descriptor_count: StaticSampler::ALL.len() as u32,
            },
            vk::DescriptorPoolSize {
                ty: vk::DescriptorType::STORAGE_IMAGE,
                descriptor_count: BINDLESS_CAPACITY + BINDLESS_3D_CAPACITY,
            },
        ];
        if self.accels {
            sizes.push(vk::DescriptorPoolSize {
                ty: vk::DescriptorType::ACCELERATION_STRUCTURE_KHR,
                descriptor_count: ACCEL_CAPACITY,
            });
        }
        let info = vk::DescriptorPoolCreateInfo::default()
            .flags(vk::DescriptorPoolCreateFlags::UPDATE_AFTER_BIND)
            .max_sets(self.layouts.len() as u32)
            .pool_sizes(&sizes);
        // SAFETY: `info` is valid for the call.
        unsafe { self.device.create_descriptor_pool(&info, None) }
            .map_err(|e| error("vkCreateDescriptorPool", e))
    }

    fn allocate_sets(&self) -> Result<Vec<vk::DescriptorSet>, RhiError> {
        let info = vk::DescriptorSetAllocateInfo::default()
            .descriptor_pool(self.pool)
            .set_layouts(&self.layouts);
        // SAFETY: the pool has room for exactly these sets.
        unsafe { self.device.allocate_descriptor_sets(&info) }
            .map_err(|e| error("vkAllocateDescriptorSets", e))
    }

    fn point_set0_at(&self, set: vk::DescriptorSet, addresses: &VkBuffer) {
        let info = [vk::DescriptorBufferInfo::default()
            .buffer(addresses.raw)
            .offset(0)
            .range(vk::WHOLE_SIZE)];
        let write = vk::WriteDescriptorSet::default()
            .dst_set(set)
            .dst_binding(0)
            .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
            .buffer_info(&info);
        // SAFETY: the set is new and unused; the buffer is live.
        unsafe { self.device.update_descriptor_sets(&[write], &[]) };
    }

    fn destroy(&mut self) {
        // SAFETY: the objects were created from this device and are no longer in use.
        unsafe {
            if self.pool != vk::DescriptorPool::null() {
                self.device.destroy_descriptor_pool(self.pool, None);
            }
            if self.pipeline_layout != vk::PipelineLayout::null() {
                self.device
                    .destroy_pipeline_layout(self.pipeline_layout, None);
            }
            for layout in self.layouts.drain(..) {
                self.device.destroy_descriptor_set_layout(layout, None);
            }
            for sampler in self.samplers.drain(..) {
                self.device.destroy_sampler(sampler, None);
            }
        }
    }
}

fn table_flags() -> vk::DescriptorBindingFlags {
    vk::DescriptorBindingFlags::PARTIALLY_BOUND
        | vk::DescriptorBindingFlags::UPDATE_AFTER_BIND
        | vk::DescriptorBindingFlags::UPDATE_UNUSED_WHILE_PENDING
}

fn create_address_table(ctx: &mut Ctx<'_>) -> Result<VkBuffer, RhiError> {
    use concordia_rhi::{BufferDesc, BufferUsage, MemoryLocation};
    let desc = BufferDesc {
        size: std::num::NonZeroU64::new(u64::from(BINDLESS_CAPACITY) * 8)
            .unwrap_or(std::num::NonZeroU64::MIN),
        usage: BufferUsage::STORAGE,
        memory: MemoryLocation::Upload,
        label: "bindless buffer addresses".into(),
    };
    let mut table = resources::create_buffer(ctx, &desc, false)?;
    table.mapped()?.fill(0);
    Ok(table)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slots_are_dense_reused_and_bounded() {
        let mut slots = Indices::default();
        assert_eq!((slots.take(), slots.take()), (Some(0), Some(1)));
        slots.give_back(0);
        assert_eq!(slots.take(), Some(0));
        for _ in 2..BINDLESS_CAPACITY {
            assert!(slots.take().is_some());
        }
        assert_eq!(slots.take(), None, "all {BINDLESS_CAPACITY} taken");
    }
}
