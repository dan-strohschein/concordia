//! Mesh distance fields on the GPU (M9 9.1b, ADR-0201): every field level's bricks quantized to
//! 8 bits into one 3D atlas texture (9.0b3), with per-level records and brick tables in bindless
//! buffers that `shaders/sdf.slang` reads.

use std::num::{NonZeroU32, NonZeroU64};

use concordia_rhi::{
    BufferDesc, BufferUsage, Command, CommandList, Device, Format, MemoryLocation, Texture,
    TextureDesc, TextureDimension, TextureUsage,
};
use concordia_sdf::{BRICK, BRICK_SAMPLES, EMPTY_INSIDE, EMPTY_OUTSIDE, MeshSdf};

use crate::RenderError;
use crate::gi::Slot;

/// Samples along a brick's side in the atlas.
const SIDE: u32 = BRICK + 1;

/// Where one field level's record sits, and its field's first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PackedLevel {
    /// The field's index in the packed list.
    pub field: u32,
    /// The level within the field.
    pub level: u32,
    /// The record index of the field's level 0 (`sdf_field(fields, first + level)`).
    pub first_level_of_field: u32,
}

/// Fields packed for the GPU.
#[derive(Debug, Clone)]
pub(crate) struct Packed {
    /// The atlas's texels (R8, x fastest), `side · 8` per axis.
    pub atlas: Vec<u8>,
    /// Every level's brick table: an atlas slot, or the empty markers.
    pub tables: Vec<u32>,
    /// Four uint4 rows per level (`sdf.slang`'s `SdfField`).
    pub records: Vec<[u32; 4]>,
    /// One per level, in record order.
    pub levels: Vec<PackedLevel>,
    /// Atlas slots used.
    pub bricks: u32,
}

/// A distance as 8 bits over ±`band` (clamped).
pub(crate) fn quantize(d: f32, band: f32) -> u8 {
    ((d / band).clamp(-1.0, 1.0) * 0.5 + 0.5)
        .mul_add(255.0, 0.0)
        .round() as u8
}

/// [`quantize`]'s inverse.
pub(crate) fn dequantize(q: u8, band: f32) -> f32 {
    (f32::from(q) / 255.0 * 2.0 - 1.0) * band
}

/// Packs `fields` into an atlas of `side`³ brick slots (an error when they don't fit).
pub(crate) fn pack(fields: &[&MeshSdf], side: u32) -> Result<Packed, RenderError> {
    let texels = side * SIDE;
    let capacity = side.pow(3);
    let mut packed = Packed {
        atlas: vec![255; (texels as usize).pow(3)],
        tables: Vec::new(),
        records: Vec::new(),
        levels: Vec::new(),
        bricks: 0,
    };
    for (f, field) in fields.iter().enumerate() {
        let first = packed.levels.len() as u32;
        let band_voxels = field.band_width() / field.voxel(0);
        for k in 0..field.levels() {
            let Some(level) = field.level(k) else {
                continue;
            };
            let stored = (level.data.len() / BRICK_SAMPLES) as u32;
            if packed.bricks + stored > capacity {
                return Err(RenderError::InvalidSettings(format!(
                    "distance-field atlas: {} bricks don't fit its {capacity} slots",
                    packed.bricks + stored
                )));
            }
            let band = level.voxel * band_voxels;
            let base = packed.bricks;
            let table = packed.tables.len() as u32;
            packed.tables.extend(level.table.iter().map(|&e| match e {
                EMPTY_INSIDE | EMPTY_OUTSIDE => e,
                b => base + b,
            }));
            for b in 0..stored {
                let slot = base + b;
                let at =
                    [slot % side, (slot / side) % side, slot / (side * side)].map(|c| c * SIDE);
                let samples =
                    &level.data[b as usize * BRICK_SAMPLES..(b as usize + 1) * BRICK_SAMPLES];
                for (s, &d) in samples.iter().enumerate() {
                    let s = s as u32;
                    let local = [s % SIDE, (s / SIDE) % SIDE, s / (SIDE * SIDE)];
                    let [x, y, z] = [0, 1, 2].map(|i| (at[i] + local[i]) as usize);
                    let t = texels as usize;
                    packed.atlas[x + t * (y + t * z)] = quantize(d, band);
                }
            }
            packed.bricks += stored;
            let (origin, far) = field.bounds();
            let f32s = |v: [f32; 4]| v.map(f32::to_bits);
            packed
                .records
                .push(f32s([origin.x, origin.y, origin.z, level.voxel]));
            packed
                .records
                .push([level.bricks.x, level.bricks.y, level.bricks.z, table]);
            packed.records.push([band.to_bits(), side, 0, 0]);
            packed.records.push(f32s([far.x, far.y, far.z, 0.0]));
            packed.levels.push(PackedLevel {
                field: f as u32,
                level: k as u32,
                first_level_of_field: first,
            });
        }
    }
    Ok(packed)
}

/// The bricks `fields` store over all their levels (the atlas slots they take).
pub(crate) fn stored_bricks(fields: &[&MeshSdf]) -> u32 {
    fields
        .iter()
        .flat_map(|f| (0..f.levels()).filter_map(|k| f.level(k)))
        .map(|level| (level.data.len() / BRICK_SAMPLES) as u32)
        .sum()
}

/// The fields' GPU form: the atlas texture and the records and tables buffers.
pub(crate) struct SdfAtlas {
    side: u32,
    texture: Texture,
    texture_index: u32,
    records: Slot,
    tables: Slot,
    /// Each packed field's first record.
    firsts: Vec<u32>,
}

impl SdfAtlas {
    /// An empty atlas of `side`³ brick slots (each 8³ texels of R8).
    pub(crate) fn new(device: &dyn Device, side: u32) -> Result<Self, RenderError> {
        let (texture, texture_index) = Self::texture(device, side)?;
        Ok(Self {
            side,
            texture,
            texture_index,
            records: Slot::default(),
            tables: Slot::default(),
            firsts: Vec::new(),
        })
    }

    /// The atlas texture for `side`³ slots and its bindless index.
    fn texture(device: &dyn Device, side: u32) -> Result<(Texture, u32), RenderError> {
        let texels = NonZeroU32::new(side * SIDE)
            .ok_or_else(|| RenderError::InvalidSettings("distance-field atlas: no slots".into()))?;
        let texture = device.create_texture(&TextureDesc {
            width: texels,
            height: texels,
            depth: texels,
            dimension: TextureDimension::D3,
            format: Format::R8Unorm,
            usage: TextureUsage::SAMPLED | TextureUsage::BINDLESS | TextureUsage::COPY_DST,
            label: "sdf atlas".into(),
            ..TextureDesc::default()
        })?;
        let texture_index = device.texture_index(texture)?.0;
        Ok((texture, texture_index))
    }

    /// Slots along each side of the atlas.
    #[cfg(test)]
    pub(crate) fn side(&self) -> u32 {
        self.side
    }

    /// Grows the atlas until `bricks` fit (M9 9.10: a project's many meshes, with Photon on by
    /// default), as far as the device's 3D textures allow; a larger atlas replaces the texture.
    fn grow_for(&mut self, device: &dyn Device, bricks: u32) -> Result<(), RenderError> {
        let mut side = self.side;
        while side.pow(3) < bricks {
            side += 1;
        }
        if side == self.side {
            return Ok(());
        }
        let largest = device.caps().max_texture_3d / SIDE;
        if side > largest {
            // `pack` names the overflow.
            return Ok(());
        }
        let (texture, texture_index) = Self::texture(device, side)?;
        device.destroy_texture(self.texture);
        (self.side, self.texture, self.texture_index) = (side, texture, texture_index);
        Ok(())
    }

    /// Packs `fields` and uploads them (replacing what was there), waiting for the copy.
    pub(crate) fn set_fields(
        &mut self,
        device: &dyn Device,
        fields: &[&MeshSdf],
    ) -> Result<(), RenderError> {
        self.grow_for(device, stored_bricks(fields))?;
        let packed = pack(fields, self.side)?;
        let words = |rows: &[[u32; 4]]| -> Vec<u8> {
            rows.iter()
                .flatten()
                .flat_map(|w| w.to_le_bytes())
                .collect()
        };
        self.records
            .write(device, &words(&packed.records), "sdf records")?;
        let tables: Vec<u8> = packed.tables.iter().flat_map(|w| w.to_le_bytes()).collect();
        self.tables.write(device, &tables, "sdf tables")?;
        let staging = device.create_buffer(&BufferDesc {
            size: NonZeroU64::new(packed.atlas.len() as u64).unwrap_or(NonZeroU64::MIN),
            usage: BufferUsage::COPY_SRC,
            memory: MemoryLocation::Upload,
            label: "sdf atlas staging".into(),
        })?;
        let copied = device
            .write_buffer(staging, 0, &packed.atlas)
            .and_then(|()| {
                let mut list = CommandList::new("sdf atlas upload");
                list.push(Command::CopyBufferToTexture {
                    src: staging,
                    offset: 0,
                    bytes_per_row: self.side * SIDE,
                    dst: self.texture,
                    mip: 0,
                    region: None,
                });
                concordia_rhi::transfer::submit_and_wait(device, &list)
            });
        device.destroy_buffer(staging);
        copied?;
        self.firsts = packed
            .levels
            .iter()
            .filter(|l| l.level == 0)
            .map(|l| l.first_level_of_field)
            .collect();
        Ok(())
    }

    /// The bindless indices `sdf.slang` takes: records, tables, atlas.
    pub(crate) fn refs(&self) -> [u32; 3] {
        [
            self.records.index(),
            self.tables.index(),
            self.texture_index,
        ]
    }

    /// The record of field `i`'s level 0 (its level k is `first_record(i) + k`).
    pub(crate) fn first_record(&self, i: usize) -> u32 {
        self.firsts.get(i).copied().unwrap_or(0)
    }

    /// Frees the texture and buffers.
    pub(crate) fn destroy(self, device: &dyn Device) {
        device.destroy_texture(self.texture);
        for slot in [self.records, self.tables] {
            if let Ok(b) = slot.buffer() {
                device.destroy_buffer(b);
            }
        }
    }
}

/// What hardware trilinear filtering may add to a distance sampled from voxels of `voxel` (tests):
/// Vulkan allows filter weights of 4 sub-texel bits (`subTexelPrecisionBits`' minimum), an error
/// of 1/32 texel per axis, so under √3/32 voxels for a field whose gradient is at most 1.
#[cfg(test)]
pub(crate) fn sampler_error(voxel: f32) -> f32 {
    voxel / 16.0
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU32;

    use concordia_assets::shapes;
    use concordia_core::math::Vec3;
    use concordia_sdf::{MeshSdf, SdfSettings};

    use super::*;

    fn field(resolution: u32, mips: u32) -> MeshSdf {
        let mesh = shapes::sphere(1.0, 48, 24);
        MeshSdf::build(
            &mesh.positions,
            &mesh.indices,
            &SdfSettings {
                resolution: NonZeroU32::new(resolution).unwrap(),
                mips,
                ..SdfSettings::default()
            },
        )
        .unwrap()
    }

    #[test]
    fn packing_places_every_stored_brick_and_quantizes_by_the_band() {
        let (a, b) = (field(24, 2), field(16, 1));
        let packed = pack(&[&a, &b], 8).unwrap();
        let stored: usize = [&a, &b]
            .iter()
            .flat_map(|f| {
                (0..f.levels())
                    .map(|k| f.level(k).unwrap().data.len() / concordia_sdf::BRICK_SAMPLES)
            })
            .sum();
        assert_eq!(
            packed.bricks, stored as u32,
            "every stored brick has a slot"
        );
        assert_eq!(packed.levels.len(), 3, "one record per field level");
        assert_eq!(
            packed.atlas.len(),
            (8 * 8) * (8 * 8) * (8 * 8),
            "a 64³ R8 atlas"
        );
        assert_eq!(quantize(0.0, 1.0), 128);
        assert_eq!(quantize(-5.0, 1.0), 0, "clamped to the band");
        assert_eq!(quantize(5.0, 1.0), 255);
        assert!((dequantize(quantize(0.3, 1.0), 1.0) - 0.3).abs() <= 1.0 / 255.0);
        assert_eq!(
            packed.levels[2].first_level_of_field, 2,
            "the second field's records follow"
        );
    }

    #[test]
    fn packing_past_the_atlas_is_an_error() {
        let big = field(64, 1);
        let err = pack(&[&big], 2).expect_err("too many bricks for 2³ slots");
        assert!(err.to_string().contains("atlas"), "{err}");
    }

    #[test]
    fn gpu_sdf_samples_match_the_cpu_field() {
        let Some(device) = crate::test_gpu::device() else {
            return;
        };
        let field = field(32, 2);
        let mut atlas = SdfAtlas::new(device.as_ref(), 16).unwrap();
        atlas.set_fields(device.as_ref(), &[&field]).unwrap();
        assert_eq!(atlas.side(), 16, "the fields fit: the atlas keeps its size");
        assert_gpu_samples_match(device.as_ref(), &atlas, &field);
        atlas.destroy(device.as_ref());
    }

    /// M9 9.10: fields that outgrow the atlas grow it (Lamplight's meshes took 4,207 slots of
    /// the default 4,096 once Photon was the default), and the grown atlas reads the same.
    #[test]
    fn an_atlas_grows_to_hold_its_fields() {
        let Some(device) = crate::test_gpu::device() else {
            return;
        };
        let field = field(32, 2);
        let bricks = stored_bricks(&[&field]);
        assert!(bricks > 8, "the field outgrows a 2³ atlas: {bricks} bricks");
        let mut atlas = SdfAtlas::new(device.as_ref(), 2).unwrap();
        atlas.set_fields(device.as_ref(), &[&field]).unwrap();
        let side = atlas.side();
        assert!(
            side.pow(3) >= bricks && (side - 1).pow(3) < bricks,
            "the smallest atlas that holds {bricks} bricks: {side}³"
        );
        assert_gpu_samples_match(device.as_ref(), &atlas, &field);
        atlas.destroy(device.as_ref());
    }

    /// The GPU's samples of `atlas` (holding only `field`) match the CPU field, at both levels.
    fn assert_gpu_samples_match(device: &dyn Device, atlas: &SdfAtlas, field: &MeshSdf) {
        use concordia_rhi::{BufferDesc, BufferUsage, Command, MemoryLocation};
        let (lo, hi) = field.bounds();
        let mut points = Vec::new();
        for i in 0..512u32 {
            let t = Vec3::new(
                (i % 8) as f32 + 0.37,
                ((i / 8) % 8) as f32 + 0.61,
                (i / 64) as f32 + 0.13,
            ) / 8.0;
            // A quarter beyond the bounds on every side: outside, at least the distance to them.
            points.push(lo + (hi - lo) * (t * 1.5 - Vec3::splat(0.25)));
        }
        let bytes: Vec<u8> = points
            .iter()
            .flat_map(|p| [p.x, p.y, p.z, 0.0])
            .flat_map(f32::to_le_bytes)
            .collect();
        let input = concordia_rhi::transfer::upload(device, &bytes, "sdf points").unwrap();
        let out = device
            .create_buffer(&BufferDesc {
                size: std::num::NonZeroU64::new(512 * 2 * 4).unwrap(),
                usage: BufferUsage::STORAGE | BufferUsage::BINDLESS | BufferUsage::COPY_SRC,
                memory: MemoryLocation::GpuOnly,
                label: "sdf out".into(),
            })
            .unwrap();
        let pipeline = crate::test_gpu::compute(device, "sdf_check.slang", "sdf_probe");
        let refs = atlas.refs();
        let index = |b| device.buffer_index(b).unwrap().0;
        let push: Vec<u8> = [refs[0], refs[1], refs[2], index(input), index(out), 512]
            .iter()
            .flat_map(|w| w.to_le_bytes())
            .collect();
        crate::test_gpu::run_commands(
            device,
            [
                Command::SetPipeline(pipeline),
                Command::PushConstants(push),
                Command::Dispatch { groups: [8, 1, 1] },
            ],
        );
        let got = crate::test_gpu::download(device, out, 512 * 2 * 4);
        for level in 0..2usize {
            let step = 2.0 * field.voxel(level) * 4.0 / 255.0; // the band over 8 bits
            let filtering = sampler_error(field.voxel(level));
            for (i, p) in points.iter().enumerate() {
                let gpu = f32::from_bits(got[i * 2 + level]);
                let cpu = field.distance_at(level, *p);
                assert!(
                    (gpu - cpu).abs() <= step + filtering + 1e-3,
                    "level {level} at {p}: GPU {gpu}, CPU {cpu}"
                );
            }
        }
    }
}
