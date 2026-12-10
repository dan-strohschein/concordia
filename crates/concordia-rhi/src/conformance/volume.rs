//! Conformance cases for 3D textures (M9 9.0b3): whole-mip uploads and readback, trilinear
//! sampling, storage writes seen by a later dispatch, and box copies. A device whose
//! `max_texture_3d` is 0 refuses them; the cases then end.

use std::num::NonZeroU32;

use crate::command::{Command, CommandList, TextureOrigin};
use crate::device::Device;
use crate::format::Format;
use crate::handle::Texture;
use crate::resource::{BufferUsage, MemoryLocation, TextureDesc, TextureDimension, TextureUsage};

use super::Harness;
use super::util::{buffer, compute_entry, download, push, run, upload};

fn nz(v: u32) -> NonZeroU32 {
    NonZeroU32::new(v).expect("non-zero")
}

fn volume_desc(side: u32, format: Format, usage: TextureUsage) -> TextureDesc {
    TextureDesc {
        width: nz(side),
        height: nz(side),
        depth: nz(side),
        dimension: TextureDimension::D3,
        format,
        usage,
        label: "volume".into(),
        ..TextureDesc::default()
    }
}

/// A volume, or `None` (after checking the refusal) on a device without 3D textures.
fn volume(device: &dyn Device, side: u32, format: Format, usage: TextureUsage) -> Option<Texture> {
    let made = device.create_texture(&volume_desc(side, format, usage));
    if device.caps().max_texture_3d == 0 {
        assert!(made.is_err(), "a device without 3D textures refuses them");
        return None;
    }
    Some(made.expect("create a 3D texture"))
}

/// `side`³ R32Float texels, each x + 10 y + 100 z.
fn ramp(side: u32) -> Vec<f32> {
    let mut v = Vec::new();
    for z in 0..side {
        for y in 0..side {
            for x in 0..side {
                v.push((x + 10 * y + 100 * z) as f32);
            }
        }
    }
    v
}

fn bytes(values: &[f32]) -> Vec<u8> {
    values.iter().flat_map(|f| f.to_le_bytes()).collect()
}

fn floats(bytes: &[u8]) -> Vec<f32> {
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| f32::from_le_bytes(*c))
        .collect()
}

/// Uploads `values` (R32Float, tightly packed) into mip 0 of `texture`.
fn fill(device: &dyn Device, texture: Texture, side: u32, values: &[f32]) {
    let data = bytes(values);
    let staging = buffer(
        device,
        data.len() as u64,
        BufferUsage::COPY_SRC,
        MemoryLocation::Upload,
    );
    device
        .write_buffer(staging, 0, &data)
        .expect("write staging");
    let mut list = CommandList::new("fill volume");
    list.push(Command::CopyBufferToTexture {
        src: staging,
        offset: 0,
        bytes_per_row: side * 4,
        dst: texture,
        mip: 0,
        region: None,
    });
    run(device, &list);
    device.destroy_buffer(staging);
}

/// Mip 0 of an R32Float `side`³ texture, read back.
fn read_back(device: &dyn Device, texture: Texture, side: u32) -> Vec<f32> {
    let size = u64::from(side * side * side * 4);
    let readback = buffer(
        device,
        size,
        BufferUsage::COPY_DST,
        MemoryLocation::Readback,
    );
    let mut list = CommandList::new("read volume");
    list.push(Command::CopyTextureToBuffer {
        src: texture,
        mip: 0,
        dst: readback,
        offset: 0,
        bytes_per_row: side * 4,
    });
    run(device, &list);
    floats(&device.read_buffer(readback, 0, size).expect("read"))
}

/// Every slice of a whole-mip upload comes back in place.
pub fn texture_3d_round_trips_through_upload_and_readback(device: &dyn Device, _h: &Harness<'_>) {
    let usage = TextureUsage::COPY_DST | TextureUsage::COPY_SRC | TextureUsage::SAMPLED;
    let Some(texture) = volume(device, 4, Format::R32Float, usage) else {
        return;
    };
    let values = ramp(4);
    fill(device, texture, 4, &values);
    assert_eq!(read_back(device, texture, 4), values);
    device.destroy_texture(texture);
}

/// A 2³ volume sampled at its centre with linear filtering returns the mean of its corners.
pub fn texture_3d_samples_trilinearly(device: &dyn Device, h: &Harness<'_>) {
    let usage = TextureUsage::COPY_DST | TextureUsage::SAMPLED | TextureUsage::BINDLESS;
    let Some(texture) = volume(device, 2, Format::R32Float, usage) else {
        return;
    };
    let corners: Vec<f32> = (0..8).map(|k| (k * 8) as f32).collect();
    fill(device, texture, 2, &corners);
    let index = device.texture_index(texture).expect("a bindless slot").0;
    let out = upload(device, &[0u8; 16]);
    let pipeline = compute_entry(device, h, "volume", "sample_volume");
    let mut list = CommandList::new("sample volume");
    list.push(Command::SetPipeline(pipeline))
        .push(push(
            &[index, device.buffer_index(out).unwrap().0, 2, 0],
            &[],
        ))
        .push(Command::Dispatch { groups: [1, 1, 1] });
    run(device, &list);
    let got = floats(&download(device, out, 16))[0];
    assert!((got - 28.0).abs() < 1e-3, "centre is the mean 28: {got}");
    device.destroy_texture(texture);
}

/// One dispatch writes a storage volume; the next reads every texel of it.
pub fn texture_3d_storage_writes_are_visible_to_a_later_dispatch(
    device: &dyn Device,
    h: &Harness<'_>,
) {
    let usage = TextureUsage::STORAGE | TextureUsage::BINDLESS;
    let Some(texture) = volume(device, 4, Format::R32Float, usage) else {
        return;
    };
    let index = device.texture_index(texture).expect("a bindless slot").0;
    let out = upload(device, &[0u8; 4 * 64]);
    let out_index = device.buffer_index(out).unwrap().0;
    let (write, read) = (
        compute_entry(device, h, "volume", "write_volume"),
        compute_entry(device, h, "volume", "read_volume"),
    );
    let mut list = CommandList::new("volume storage");
    list.push(Command::SetPipeline(write))
        .push(push(&[index, out_index, 4, 0], &[]))
        .push(Command::Dispatch { groups: [1, 1, 1] })
        .push(Command::SetPipeline(read))
        .push(push(&[index, out_index, 4, 0], &[]))
        .push(Command::Dispatch { groups: [1, 1, 1] });
    run(device, &list);
    assert_eq!(floats(&download(device, out, 4 * 64)), ramp(4));
    device.destroy_texture(texture);
}

/// A box copy moves exactly its region, in all three axes.
pub fn texture_3d_box_copy_moves_only_its_region(device: &dyn Device, _h: &Harness<'_>) {
    let usage = TextureUsage::COPY_DST | TextureUsage::COPY_SRC | TextureUsage::SAMPLED;
    let (Some(src), Some(dst)) = (
        volume(device, 4, Format::R32Float, usage),
        volume(device, 4, Format::R32Float, usage),
    ) else {
        return;
    };
    let values = ramp(4);
    fill(device, src, 4, &values);
    fill(device, dst, 4, &[-1.0; 64]);
    let mut list = CommandList::new("box copy");
    list.push(Command::CopyTexture {
        src,
        src_origin: TextureOrigin {
            mip: 0,
            x: 1,
            y: 0,
            z: 2,
        },
        dst,
        dst_origin: TextureOrigin {
            mip: 0,
            x: 0,
            y: 2,
            z: 1,
        },
        extent: [nz(2), nz(2), nz(2)],
    });
    run(device, &list);
    let got = read_back(device, dst, 4);
    for z in 0..4u32 {
        for y in 0..4u32 {
            for x in 0..4u32 {
                let inside = x < 2 && (2..4).contains(&y) && (1..3).contains(&z);
                let want = match inside {
                    true => ((x + 1) + 10 * (y - 2) + 100 * (z + 1)) as f32,
                    false => -1.0,
                };
                let at = (x + 4 * (y + 4 * z)) as usize;
                assert_eq!(got[at], want, "texel ({x}, {y}, {z})");
            }
        }
    }
    device.destroy_texture(src);
    device.destroy_texture(dst);
}
