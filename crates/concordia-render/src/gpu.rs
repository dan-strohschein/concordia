//! GPU resources: batched uploads and the mesh/texture caches.

use std::collections::BTreeMap;
use std::num::{NonZeroU32, NonZeroU64};

use concordia_assets::{AssetRef, LutData, MeshData, TextureData, TextureFormat};
use concordia_cluster::MAX_LODS;
use concordia_core::math::Vec3;
use concordia_rhi::{
    Buffer, BufferDesc, BufferUsage, Command, CommandList, Device, Format, MemoryLocation,
    QueueKind, RhiError, SampleCount, Submit, Texture, TextureDesc, TextureDimension, TextureUsage,
};

/// Buffers reused across frames (per-frame data, staging, readback), matched by usage and memory.
#[derive(Debug, Default)]
pub(crate) struct BufferPool {
    free: Vec<(Buffer, BufferDesc)>,
    out: BTreeMap<Buffer, BufferDesc>,
    /// Buffers created so far (for `RenderStats::allocations`).
    pub(crate) created: usize,
}

/// A pool shared by the renderer and its per-frame uploads.
pub(crate) type SharedPool = std::sync::Arc<std::sync::Mutex<BufferPool>>;

impl BufferPool {
    /// Free buffers kept for reuse; beyond this the oldest are destroyed.
    const KEEP: usize = 64;

    /// A buffer with `desc`'s usage and memory and at least its size (capacity is a power of two).
    pub(crate) fn take(
        &mut self,
        device: &dyn Device,
        desc: &BufferDesc,
    ) -> Result<Buffer, RhiError> {
        let fits = |d: &BufferDesc| {
            d.usage == desc.usage
                && d.memory == desc.memory
                && d.size >= desc.size
                && d.size.get() <= desc.size.get().next_power_of_two().max(256)
        };
        if let Some(i) = self.free.iter().position(|(_, d)| fits(d)) {
            let (buffer, d) = self.free.swap_remove(i);
            self.out.insert(buffer, d);
            return Ok(buffer);
        }
        let size =
            NonZeroU64::new(desc.size.get().next_power_of_two().max(256)).unwrap_or(desc.size);
        let d = BufferDesc {
            size,
            ..desc.clone()
        };
        let buffer = device.create_buffer(&d)?;
        self.created += 1;
        self.out.insert(buffer, d);
        Ok(buffer)
    }

    /// Takes back a buffer from [`BufferPool::take`] (the GPU must be done with it); `false` if it
    /// is not the pool's.
    pub(crate) fn give(&mut self, device: &dyn Device, buffer: Buffer) -> bool {
        let Some(desc) = self.out.remove(&buffer) else {
            return false;
        };
        self.free.push((buffer, desc));
        if self.free.len() > Self::KEEP {
            let (oldest, _) = self.free.remove(0);
            device.destroy_buffer(oldest);
        }
        true
    }

    /// Destroys every free buffer.
    pub(crate) fn clear(&mut self, device: &dyn Device) {
        self.free
            .drain(..)
            .for_each(|(b, _)| device.destroy_buffer(b));
    }
}

/// Copies recorded now and submitted together by [`Uploads::flush`], or recorded at the start of
/// a frame by [`Uploads::into_commands`].
pub(crate) struct Uploads {
    list: CommandList,
    staging: Vec<Buffer>,
    buffers: Vec<Buffer>,
    textures: Vec<Texture>,
    /// Where per-frame buffers come from (none: create and destroy them).
    pool: Option<SharedPool>,
    /// Bytes staged so far.
    staged: u64,
}

impl Uploads {
    pub(crate) fn new() -> Self {
        Self {
            list: CommandList::new("uploads"),
            staging: Vec::new(),
            buffers: Vec::new(),
            textures: Vec::new(),
            pool: None,
            staged: 0,
        }
    }

    /// Uploads whose buffers come from (and, once their frame retires, go back to) `pool`.
    pub(crate) fn pooled(pool: SharedPool) -> Self {
        Self {
            pool: Some(pool),
            ..Self::new()
        }
    }

    /// A buffer for `desc`, from the pool when there is one.
    pub(crate) fn alloc(&self, device: &dyn Device, desc: &BufferDesc) -> Result<Buffer, RhiError> {
        match &self.pool {
            Some(pool) => pool
                .lock()
                .map_err(|_| RhiError::invalid("buffer pool", "poisoned"))?
                .take(device, desc),
            None => device.create_buffer(desc),
        }
    }

    fn stage(&mut self, device: &dyn Device, bytes: &[u8]) -> Result<Buffer, RhiError> {
        let staging = self.staging(device, bytes.len())?;
        device.write_buffer(staging, 0, bytes)?;
        Ok(staging)
    }

    /// A staging buffer for `len` bytes.
    fn staging(&mut self, device: &dyn Device, len: usize) -> Result<Buffer, RhiError> {
        let staging = self.alloc(
            device,
            &BufferDesc {
                size: nonzero(len),
                usage: BufferUsage::COPY_SRC,
                memory: MemoryLocation::Upload,
                label: "staging".into(),
            },
        )?;
        self.staging.push(staging);
        self.staged += len as u64;
        Ok(staging)
    }

    /// Bytes staged for upload so far.
    pub(crate) fn staged_bytes(&self) -> u64 {
        self.staged
    }

    /// A GPU-only bindless buffer holding `bytes` (at least 16 bytes, so empty streams stay valid).
    pub(crate) fn buffer(
        &mut self,
        device: &dyn Device,
        bytes: &[u8],
        label: &str,
    ) -> Result<Buffer, RhiError> {
        self.buffer_with(device, bytes, label, BufferUsage::empty())
    }

    /// [`Uploads::buffer`] with `extra` usages too (an index buffer's `INDEX`).
    pub(crate) fn buffer_with(
        &mut self,
        device: &dyn Device,
        bytes: &[u8],
        label: &str,
        extra: BufferUsage,
    ) -> Result<Buffer, RhiError> {
        let padded;
        let bytes = match bytes.len() {
            0..16 => {
                padded = [bytes, &[0u8; 16][bytes.len()..]].concat();
                &padded[..]
            }
            _ => bytes,
        };
        let gpu = self.gpu_only(device, bytes.len(), label, extra)?;
        self.write_into(device, gpu, bytes)?;
        Ok(gpu)
    }

    /// [`Uploads::buffer`] of `len` bytes that `fill` writes straight into the staging memory.
    pub(crate) fn buffer_filled(
        &mut self,
        device: &dyn Device,
        len: usize,
        label: &str,
        fill: &mut dyn FnMut(&mut [u8]),
    ) -> Result<Buffer, RhiError> {
        if len < 16 {
            let mut bytes = vec![0; len];
            fill(&mut bytes);
            return self.buffer(device, &bytes, label);
        }
        let gpu = self.gpu_only(device, len, label, BufferUsage::empty())?;
        let staging = self.staging(device, len)?;
        device.fill_buffer(staging, 0, len, fill)?;
        self.copy_staged(staging, gpu, 0, len);
        Ok(gpu)
    }

    /// A GPU-only bindless buffer of `len` bytes, to copy into.
    fn gpu_only(
        &mut self,
        device: &dyn Device,
        len: usize,
        label: &str,
        extra: BufferUsage,
    ) -> Result<Buffer, RhiError> {
        let usage = BufferUsage::STORAGE | BufferUsage::BINDLESS | BufferUsage::COPY_DST | extra;
        let desc = BufferDesc {
            size: nonzero(len),
            usage,
            memory: MemoryLocation::GpuOnly,
            label: label.into(),
        };
        let gpu = self.alloc(device, &desc)?;
        self.buffers.push(gpu);
        Ok(gpu)
    }

    /// Copies `bytes` into the start of the existing buffer `dst` (it needs `COPY_DST` usage).
    pub(crate) fn write_into(
        &mut self,
        device: &dyn Device,
        dst: Buffer,
        bytes: &[u8],
    ) -> Result<(), RhiError> {
        self.copy_into(device, dst, 0, bytes)
    }

    /// Copies `bytes` into a shader-read buffer `dst` from byte `offset` (a transient mesh's
    /// range update); the upload barrier makes the copy visible to shaders again.
    pub(crate) fn write_at(
        &mut self,
        device: &dyn Device,
        dst: Buffer,
        offset: u64,
        bytes: &[u8],
    ) -> Result<(), RhiError> {
        if bytes.is_empty() {
            return Ok(());
        }
        // Earlier frames read it: their reads finish before the copy writes.
        self.list.push(reread_barrier(dst));
        self.copy_into(device, dst, offset, bytes)?;
        if !self.buffers.contains(&dst) {
            self.buffers.push(dst);
        }
        Ok(())
    }

    fn copy_into(
        &mut self,
        device: &dyn Device,
        dst: Buffer,
        offset: u64,
        bytes: &[u8],
    ) -> Result<(), RhiError> {
        if bytes.is_empty() {
            return Ok(());
        }
        let src = self.stage(device, bytes)?;
        self.copy_staged(src, dst, offset, bytes.len());
        Ok(())
    }

    fn copy_staged(&mut self, src: Buffer, dst: Buffer, dst_offset: u64, len: usize) {
        self.list.push(Command::CopyBuffer {
            src,
            src_offset: 0,
            dst,
            dst_offset,
            size: len as u64,
        });
    }

    /// A sampled bindless texture with every mip of `data`.
    pub(crate) fn texture(
        &mut self,
        device: &dyn Device,
        data: &TextureData,
        label: &str,
    ) -> Result<Texture, RhiError> {
        self.texture_with(device, data, label, TextureUsage::empty())
    }

    /// [`Self::texture`] with `extra` usage (a render target's, M21 21.57).
    pub(crate) fn texture_with(
        &mut self,
        device: &dyn Device,
        data: &TextureData,
        label: &str,
        extra: TextureUsage,
    ) -> Result<Texture, RhiError> {
        let invalid = |why: String| RhiError::invalid("texture data", why);
        let width = NonZeroU32::new(data.width).ok_or_else(|| invalid("zero width".into()))?;
        let height = NonZeroU32::new(data.height).ok_or_else(|| invalid("zero height".into()))?;
        let mips =
            NonZeroU32::new(data.mips.len() as u32).ok_or_else(|| invalid("no mips".into()))?;
        let usage = TextureUsage::SAMPLED | TextureUsage::COPY_DST | TextureUsage::BINDLESS | extra;
        let format = format_of(data.format);
        let texture = device.create_texture(&TextureDesc {
            width,
            height,
            mip_levels: mips,
            samples: SampleCount::X1,
            format,
            usage,
            label: label.into(),
            ..Default::default()
        })?;
        self.textures.push(texture);
        for (mip, bytes) in data.mips.iter().enumerate() {
            let w = (data.width >> mip).max(1);
            let src = self.stage(device, bytes)?;
            let bytes_per_row = w * data.format.bytes_per_pixel() as u32;
            self.list.push(Command::CopyBufferToTexture {
                src,
                offset: 0,
                bytes_per_row,
                dst: texture,
                mip: mip as u32,
                region: None,
            });
        }
        Ok(texture)
    }

    /// A 3D colour LUT as a sampled bindless RGBA16F volume (`lut.slang`'s `lut_sample` reads it).
    pub(crate) fn lut(
        &mut self,
        device: &dyn Device,
        lut: &LutData,
        label: &str,
    ) -> Result<Texture, RhiError> {
        lut.validate()
            .map_err(|e| RhiError::invalid("lut data", e.to_string()))?;
        let side = NonZeroU32::new(lut.size())
            .ok_or_else(|| RhiError::invalid("lut data", "zero size"))?;
        let texture = device.create_texture(&TextureDesc {
            width: side,
            height: side,
            depth: side,
            dimension: TextureDimension::D3,
            format: Format::Rgba16Float,
            usage: TextureUsage::SAMPLED | TextureUsage::COPY_DST | TextureUsage::BINDLESS,
            label: label.into(),
            ..Default::default()
        })?;
        self.textures.push(texture);
        let src = self.stage(device, lut.rgba16f_bytes())?;
        self.list.push(Command::CopyBufferToTexture {
            src,
            offset: 0,
            bytes_per_row: side.get() * Format::Rgba16Float.bytes_per_pixel(),
            dst: texture,
            mip: 0,
            region: None,
        });
        Ok(texture)
    }

    /// Copies a transient texture's region update into mip 0 of the sampled texture `dst`;
    /// the upload barrier makes the copy visible to shaders again.
    pub(crate) fn write_region(
        &mut self,
        device: &dyn Device,
        dst: Texture,
        region: &concordia_assets::TextureRegion,
    ) -> Result<(), RhiError> {
        let invalid = |why: &str| RhiError::invalid("texture region", why.to_owned());
        let width = NonZeroU32::new(region.width).ok_or_else(|| invalid("zero width"))?;
        let height = NonZeroU32::new(region.height).ok_or_else(|| invalid("zero height"))?;
        let bytes_per_row =
            u32::try_from(region.bytes_per_row()).map_err(|_| invalid("rows too long"))?;
        if region.bytes.is_empty() {
            return Err(invalid("no texels"));
        }
        // Earlier frames sampled it: their reads finish before the copy writes.
        self.list.push(resample_barrier(dst));
        let src = self.stage(device, &region.bytes)?;
        self.list.push(Command::CopyBufferToTexture {
            src,
            offset: 0,
            bytes_per_row,
            dst,
            mip: 0,
            region: Some(concordia_rhi::Rect {
                x: region.x,
                y: region.y,
                width,
                height,
            }),
        });
        if !self.textures.contains(&dst) {
            self.textures.push(dst);
        }
        Ok(())
    }

    /// The copies followed by a barrier making them visible to shaders, and the staging buffers,
    /// which must live until the GPU has run the commands.
    pub(crate) fn into_commands(self) -> (CommandList, Vec<Buffer>) {
        let mut list = self.list;
        if !list.commands.is_empty() {
            list.push(upload_barrier(&self.buffers, &self.textures));
        }
        (list, self.staging)
    }

    /// Submits the copies, waits, and frees the staging buffers.
    pub(crate) fn flush(self, device: &dyn Device) -> Result<(), RhiError> {
        if !self.list.commands.is_empty() {
            device.submit(Submit {
                queue: QueueKind::Graphics,
                commands: &self.list,
                wait: &[],
                signal: &[],
            })?;
            device.wait_idle()?;
        }
        self.staging
            .into_iter()
            .for_each(|b| device.destroy_buffer(b));
        Ok(())
    }
}

fn nonzero(len: usize) -> NonZeroU64 {
    NonZeroU64::new(len as u64).unwrap_or(NonZeroU64::MIN)
}

/// The RHI format of an asset texture format.
pub(crate) fn format_of(format: TextureFormat) -> Format {
    match format {
        TextureFormat::Rgba8Srgb => Format::Rgba8UnormSrgb,
        TextureFormat::Rgba8Linear => Format::Rgba8Unorm,
        TextureFormat::Rgba16Float => Format::Rgba16Float,
        TextureFormat::R8 => Format::R8Unorm,
    }
}

/// No buffer: a stream the mesh lacks (shaders never read it).
pub(crate) const NO_BUFFER: u32 = u32::MAX;

/// A mesh's streams on the GPU (bindless indices are what shaders use).
#[derive(Debug, Clone, Copy)]
pub(crate) struct GpuMesh {
    pub(crate) indices: u32,
    pub(crate) positions: u32,
    pub(crate) normals: u32,
    pub(crate) tangents: u32,
    pub(crate) uvs: u32,
    /// The second UV set (M5 5.0), or `uvs` again for a mesh without one.
    pub(crate) uv1s: u32,
    /// Vertex colours (`float4` per vertex), or [`NO_BUFFER`] for a mesh without them (M21 21.13).
    pub(crate) colors: u32,
    /// Custom vertex data streams 0–3 (`float4` per vertex each), or [`NO_BUFFER`] (M21 21.50;
    /// 1–3 since 21.56).
    pub(crate) custom: [u32; 4],
    /// Joint indices (`uint4` per vertex), or [`NO_BUFFER`].
    pub(crate) joints: u32,
    /// Joint weights (`float4` per vertex), or [`NO_BUFFER`].
    pub(crate) weights: u32,
    /// Joints a palette must hold to skin it (the largest index plus one); 0 when unskinned.
    pub(crate) joint_count: u32,
    /// Index count (vertices drawn).
    pub(crate) count: u32,
    /// Vertex count.
    pub(crate) vertices: u32,
    /// Object-space bounds (min, max).
    pub(crate) aabb: (Vec3, Vec3),
    /// The bounds grown to hold every meshlet sphere (what VSM invalidation covers, M4 4.7b).
    pub(crate) caster_aabb: (Vec3, Vec3),
    /// The `MeshletBlob` v1 buffer's bindless index and counts, when the mesh has valid meshlets.
    pub(crate) meshlets: Option<(u32, crate::meshlet::MeshletInfo)>,
    /// Coarser levels of detail, finest first; the first `lod_count` are real (M21 21.89).
    pub(crate) lods: [GpuLod; MAX_LODS],
    /// How many of `lods` the mesh has.
    pub(crate) lod_count: u8,
    buffers: [Option<Buffer>; 14],
    lod_buffers: [Option<Buffer>; MAX_LODS],
}

/// One coarser level on the GPU: its index buffer and count, and its object-space error.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct GpuLod {
    pub(crate) indices: u32,
    pub(crate) count: u32,
    pub(crate) error: f32,
}

impl GpuMesh {
    pub(crate) fn upload(
        device: &dyn Device,
        up: &mut Uploads,
        mesh: &MeshData,
        label: &str,
    ) -> Result<Self, RhiError> {
        let bytes = |floats: &[f32]| {
            floats
                .iter()
                .flat_map(|f| f.to_le_bytes())
                .collect::<Vec<u8>>()
        };
        // Pulled by the forward pass; also an index buffer for Sparx's mesh particles (M11 11.8.3).
        let indices = up.buffer_with(
            device,
            &mesh
                .indices
                .iter()
                .flat_map(|i| i.to_le_bytes())
                .collect::<Vec<_>>(),
            label,
            BufferUsage::INDEX,
        )?;
        let positions = up.buffer(device, &bytes(mesh.positions.as_flattened()), label)?;
        let normals = up.buffer(device, &bytes(mesh.normals.as_flattened()), label)?;
        let tangents = up.buffer(device, &bytes(mesh.tangents.as_flattened()), label)?;
        let uvs = up.buffer(device, &bytes(mesh.uv0.as_flattened()), label)?;
        let uv1s = match has_uv1(mesh) {
            true => Some(up.buffer(device, &bytes(mesh.uv1.as_flattened()), label)?),
            false => None,
        };
        let colors = match has_colors(mesh) {
            true => Some(up.buffer(device, &bytes(mesh.colors.as_flattened()), label)?),
            false => None,
        };
        let mut custom = [None; 4];
        for (slot, stream) in custom.iter_mut().zip(mesh.customs()) {
            if has_custom(mesh, stream) {
                *slot = Some(up.buffer(device, &bytes(stream.as_flattened()), label)?);
            }
        }
        let skin = match skinnable(mesh) {
            true => Some((
                up.buffer(device, &joint_words(mesh), label)?,
                up.buffer(device, &bytes(mesh.weights.as_flattened()), label)?,
            )),
            false => None,
        };
        let index = |b: Buffer| device.buffer_index(b).map(|i| i.0);
        let aabb = (Vec3::from_array(mesh.aabb.0), Vec3::from_array(mesh.aabb.1));
        let caster_aabb = crate::vsm::caster_box(aabb, crate::meshlet::spheres(&mesh.meshlets));
        let blob = match meshlet_info(mesh, label) {
            Some(info) => Some((up.buffer(device, &mesh.meshlets, label)?, info)),
            None => None,
        };
        let mut lods = [GpuLod::default(); MAX_LODS];
        let mut lod_buffers = [None; MAX_LODS];
        // Meshlet-path meshes are culled by cluster and draw in full (ADR-0525).
        if blob.is_none() {
            for (k, lod) in mesh.lods.iter().take(MAX_LODS).enumerate() {
                let words: Vec<u8> = lod.indices.iter().flat_map(|i| i.to_le_bytes()).collect();
                let buffer = up.buffer_with(device, &words, label, BufferUsage::INDEX)?;
                lod_buffers[k] = Some(buffer);
                lods[k] = GpuLod {
                    indices: index(buffer)?,
                    count: lod.indices.len() as u32,
                    error: lod.error,
                };
            }
        }
        let joint_count = match skin {
            Some(_) => mesh
                .joints
                .iter()
                .flatten()
                .max()
                .map_or(0, |j| u32::from(*j) + 1),
            None => 0,
        };
        Ok(Self {
            indices: index(indices)?,
            positions: index(positions)?,
            normals: index(normals)?,
            tangents: index(tangents)?,
            uvs: index(uvs)?,
            uv1s: index(uv1s.unwrap_or(uvs))?,
            colors: colors.map_or(Ok(NO_BUFFER), index)?,
            custom: [
                custom[0].map_or(Ok(NO_BUFFER), index)?,
                custom[1].map_or(Ok(NO_BUFFER), index)?,
                custom[2].map_or(Ok(NO_BUFFER), index)?,
                custom[3].map_or(Ok(NO_BUFFER), index)?,
            ],
            joints: skin.map_or(Ok(NO_BUFFER), |(j, _)| index(j))?,
            weights: skin.map_or(Ok(NO_BUFFER), |(_, w)| index(w))?,
            joint_count,
            count: mesh.indices.len() as u32,
            vertices: mesh.positions.len() as u32,
            aabb,
            caster_aabb,
            meshlets: match blob {
                Some((b, info)) => Some((index(b)?, info)),
                None => None,
            },
            buffers: [
                Some(indices),
                Some(positions),
                Some(normals),
                Some(tangents),
                Some(uvs),
                uv1s,
                skin.map(|(j, _)| j),
                skin.map(|(_, w)| w),
                blob.map(|(b, _)| b),
                colors,
                custom[0],
                custom[1],
                custom[2],
                custom[3],
            ],
            lods,
            lod_count: lod_buffers.iter().flatten().count() as u8,
            lod_buffers,
        })
    }

    /// The mesh drawn at level `lod` (0: in full; past the last level, the coarsest).
    pub(crate) fn at_lod(mut self, lod: usize) -> Self {
        if let Some(l) = lod
            .checked_sub(1)
            .map(|k| self.lods[k.min(usize::from(self.lod_count).saturating_sub(1))])
            .filter(|_| self.lod_count > 0)
        {
            self.indices = l.indices;
            self.count = l.count;
        }
        self
    }

    /// Each coarser level's object-space error, finest first.
    pub(crate) fn lod_errors(&self) -> &[GpuLod] {
        &self.lods[..usize::from(self.lod_count)]
    }

    /// Copies a transient mesh's range update into its buffers (only the changed bytes) and
    /// takes `aabb`, its new bounds. Streams the mesh has no buffer for are skipped.
    pub(crate) fn write_range(
        &mut self,
        device: &dyn Device,
        up: &mut Uploads,
        range: &concordia_assets::MeshRange,
        aabb: ([f32; 3], [f32; 3]),
    ) -> Result<(), RhiError> {
        let floats = |values: &[f32]| {
            values
                .iter()
                .flat_map(|f| f.to_le_bytes())
                .collect::<Vec<u8>>()
        };
        let at = u64::from(range.first_vertex);
        let streams: [(usize, u64, Vec<u8>); 6] = [
            (1, 12, floats(range.positions.as_flattened())),
            (2, 12, floats(range.normals.as_flattened())),
            (3, 16, floats(range.tangents.as_flattened())),
            (4, 8, floats(range.uv0.as_flattened())),
            (5, 8, floats(range.uv1.as_flattened())),
            (9, 16, floats(range.colors.as_flattened())),
        ];
        for (slot, stride, bytes) in streams {
            if let Some(buffer) = self.buffers[slot].filter(|_| !bytes.is_empty()) {
                up.write_at(device, buffer, at * stride, &bytes)?;
            }
        }
        if let Some(buffer) = self.buffers[0].filter(|_| !range.indices.is_empty()) {
            let bytes: Vec<u8> = range.indices.iter().flat_map(|i| i.to_le_bytes()).collect();
            up.write_at(device, buffer, u64::from(range.first_index) * 4, &bytes)?;
        }
        self.aabb = (Vec3::from_array(aabb.0), Vec3::from_array(aabb.1));
        self.caster_aabb = crate::vsm::caster_box(self.aabb, crate::meshlet::spheres(&[]));
        Ok(())
    }

    /// The index buffer (`INDEX` usage; indexed draws of the mesh).
    pub(crate) fn index_buffer(&self) -> Option<Buffer> {
        self.buffers[0]
    }

    pub(crate) fn destroy(&self, device: &dyn Device) {
        self.buffers().for_each(|b| device.destroy_buffer(b));
    }

    /// The mesh's buffers.
    pub(crate) fn buffers(&self) -> impl Iterator<Item = Buffer> + '_ {
        self.buffers
            .iter()
            .chain(&self.lod_buffers)
            .flatten()
            .copied()
    }
}

/// The counts of `mesh`'s meshlets; an invalid blob is logged and the mesh drawn on the M1 path.
fn meshlet_info(mesh: &MeshData, label: &str) -> Option<crate::meshlet::MeshletInfo> {
    match crate::meshlet::MeshletInfo::of(&mesh.meshlets) {
        Ok(info) => info,
        Err(error) => {
            tracing::warn!(target: "concordia::render", mesh = label, %error, "invalid meshlets ignored; drawn without them");
            None
        }
    }
}

/// A mesh with a second UV set for every vertex.
fn has_uv1(mesh: &MeshData) -> bool {
    !mesh.uv1.is_empty() && mesh.uv1.len() == mesh.positions.len()
}

/// A mesh with a vertex colour for every vertex.
fn has_colors(mesh: &MeshData) -> bool {
    !mesh.colors.is_empty() && mesh.colors.len() == mesh.positions.len()
}

/// A custom stream of `mesh` with data for every vertex (M21 21.50).
fn has_custom(mesh: &MeshData, stream: &[[f32; 4]]) -> bool {
    !stream.is_empty() && stream.len() == mesh.positions.len()
}

/// A mesh with one joint and one weight row per vertex.
fn skinnable(mesh: &MeshData) -> bool {
    let n = mesh.positions.len();
    n > 0 && mesh.joints.len() == n && mesh.weights.len() == n
}

/// Joint indices widened to one `uint4` row per vertex.
fn joint_words(mesh: &MeshData) -> Vec<u8> {
    mesh.joints
        .iter()
        .flatten()
        .flat_map(|j| u32::from(*j).to_le_bytes())
        .collect()
}

/// Meshes and textures uploaded once and reused across frames.
#[derive(Default)]
pub(crate) struct GpuAssets {
    pub(crate) meshes: BTreeMap<AssetRef, GpuMesh>,
    /// Per skinned mesh, the bind-space box of each joint's vertices (`concordia_anim::joint_bounds`).
    pub(crate) joint_bounds: BTreeMap<AssetRef, concordia_anim::JointBounds>,
    pub(crate) textures: BTreeMap<AssetRef, (Texture, u32)>,
    /// 3D colour LUTs cameras grade with (M16 16.3b).
    pub(crate) luts: BTreeMap<AssetRef, crate::post::grade::GpuLut>,
}

impl GpuAssets {
    pub(crate) fn destroy(&mut self, device: &dyn Device) {
        self.meshes.values().for_each(|m| m.destroy(device));
        self.textures
            .values()
            .for_each(|(t, _)| device.destroy_texture(*t));
        self.meshes.clear();
        self.joint_bounds.clear();
        self.textures.clear();
        self.luts
            .values()
            .for_each(|l| device.destroy_texture(l.texture));
        self.luts.clear();
    }
}

/// Copy writes before shader reads, for freshly uploaded buffers and textures.
/// Shader reads of `buffer` (earlier frames') before a copy writes it.
fn reread_barrier(buffer: Buffer) -> Command {
    use concordia_rhi::{Access, AccessFlags, BufferBarrier, Layout, Stages};
    Command::Barrier {
        buffers: vec![BufferBarrier {
            buffer,
            before: Access {
                stages: Stages::VERTEX | Stages::FRAGMENT | Stages::COMPUTE,
                access: AccessFlags::SHADER_READ | AccessFlags::INDEX_READ,
                layout: Layout::General,
            },
            after: Access {
                stages: Stages::COPY,
                access: AccessFlags::COPY_WRITE,
                layout: Layout::General,
            },
        }],
        textures: Vec::new(),
    }
}

/// A sampled texture's earlier shader reads finish before a copy writes it.
fn resample_barrier(texture: Texture) -> Command {
    use concordia_rhi::{Access, AccessFlags, Layout, Stages, TextureBarrier};
    Command::Barrier {
        buffers: Vec::new(),
        textures: vec![TextureBarrier {
            texture,
            before: Access {
                stages: Stages::VERTEX | Stages::FRAGMENT | Stages::COMPUTE,
                access: AccessFlags::SHADER_READ,
                layout: Layout::ShaderRead,
            },
            after: Access {
                stages: Stages::COPY,
                access: AccessFlags::COPY_WRITE,
                layout: Layout::CopyDst,
            },
            aliasing: None,
        }],
    }
}

fn upload_barrier(buffers: &[Buffer], textures: &[Texture]) -> Command {
    use concordia_rhi::{Access, AccessFlags, BufferBarrier, Layout, Stages, TextureBarrier};
    let copied = |layout| Access {
        stages: Stages::COPY,
        access: AccessFlags::COPY_WRITE,
        layout,
    };
    let read = |layout| Access {
        stages: Stages::VERTEX | Stages::FRAGMENT | Stages::COMPUTE,
        access: AccessFlags::SHADER_READ,
        layout,
    };
    Command::Barrier {
        buffers: buffers
            .iter()
            .map(|&buffer| BufferBarrier {
                buffer,
                before: copied(Layout::General),
                after: read(Layout::General),
            })
            .collect(),
        textures: textures
            .iter()
            .map(|&texture| TextureBarrier {
                texture,
                before: copied(Layout::CopyDst),
                after: read(Layout::ShaderRead),
                aliasing: None,
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_full_second_set_is_uploaded() {
        let mut mesh = concordia_assets::shapes::plane([1.0, 1.0]);
        assert!(!has_uv1(&mesh), "none");
        mesh.uv1 = vec![[0.0, 0.0]; mesh.positions.len()];
        assert!(has_uv1(&mesh), "one per vertex");
        mesh.uv1.pop();
        assert!(!has_uv1(&mesh), "short of the vertices");
    }
}
