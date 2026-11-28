//! Moving bytes to and from bindless storage buffers through staging copies, and waiting for the
//! work: the plumbing compute users (the path tracer, cloth) share.

use std::num::NonZeroU64;

use crate::{
    Access, AccessFlags, Buffer, BufferBarrier, BufferDesc, BufferUsage, Command, CommandList,
    Device, Layout, MemoryLocation, QueueKind, RhiError, Stages, Submit,
};

/// The smallest buffer made, so every bindless index names real memory.
pub const MIN_BUFFER_BYTES: u64 = 16;

fn desc(size: u64, usage: BufferUsage, memory: MemoryLocation, label: &str) -> BufferDesc {
    BufferDesc {
        size: NonZeroU64::new(size.max(MIN_BUFFER_BYTES)).unwrap_or(NonZeroU64::MIN),
        usage,
        memory,
        label: label.into(),
    }
}

/// A GPU-only bindless storage buffer of `size` bytes (at least [`MIN_BUFFER_BYTES`]).
pub fn storage_buffer(device: &dyn Device, size: u64, label: &str) -> Result<Buffer, RhiError> {
    let usage = BufferUsage::STORAGE
        | BufferUsage::BINDLESS
        | BufferUsage::COPY_DST
        | BufferUsage::COPY_SRC;
    device.create_buffer(&desc(size, usage, MemoryLocation::GpuOnly, label))
}

/// A storage buffer holding `data`, zero-padded to at least [`MIN_BUFFER_BYTES`].
pub fn upload(device: &dyn Device, data: &[u8], label: &str) -> Result<Buffer, RhiError> {
    let size = (data.len() as u64).max(MIN_BUFFER_BYTES);
    let buffer = storage_buffer(device, size, label)?;
    let mut bytes = data.to_vec();
    bytes.resize(size as usize, 0);
    if let Err(e) = write(device, buffer, &bytes) {
        device.destroy_buffer(buffer);
        return Err(e);
    }
    Ok(buffer)
}

/// Overwrites the start of `buffer` with `data` through a staging copy, and waits.
pub fn write(device: &dyn Device, buffer: Buffer, data: &[u8]) -> Result<(), RhiError> {
    if data.is_empty() {
        return Ok(());
    }
    let size = data.len() as u64;
    let staging = device.create_buffer(&desc(
        size,
        BufferUsage::COPY_SRC,
        MemoryLocation::Upload,
        "staging",
    ))?;
    let copied = device.write_buffer(staging, 0, data).and_then(|()| {
        let mut list = CommandList::new("upload");
        list.push(Command::CopyBuffer {
            src: staging,
            src_offset: 0,
            dst: buffer,
            dst_offset: 0,
            size,
        });
        submit_and_wait(device, &list)
    });
    device.destroy_buffer(staging);
    copied
}

/// The first `size` bytes of `buffer`, through a readback copy.
pub fn download(device: &dyn Device, buffer: Buffer, size: u64) -> Result<Vec<u8>, RhiError> {
    let readback = device.create_buffer(&desc(
        size,
        BufferUsage::COPY_DST,
        MemoryLocation::Readback,
        "readback",
    ))?;
    let mut list = CommandList::new("download");
    list.push(Command::CopyBuffer {
        src: buffer,
        src_offset: 0,
        dst: readback,
        dst_offset: 0,
        size,
    });
    let bytes = submit_and_wait(device, &list).and_then(|()| device.read_buffer(readback, 0, size));
    device.destroy_buffer(readback);
    bytes
}

/// Submits `list` on the graphics queue and waits for the device to go idle.
pub fn submit_and_wait(device: &dyn Device, list: &CommandList) -> Result<(), RhiError> {
    device.submit(Submit {
        queue: QueueKind::Graphics,
        commands: list,
        wait: &[],
        signal: &[],
    })?;
    device.wait_idle()
}

/// Compute writes to `buffers` finish before later compute reads or writes them.
pub fn compute_barrier(buffers: &[Buffer]) -> Command {
    let written = Access {
        stages: Stages::COMPUTE,
        access: AccessFlags::SHADER_WRITE,
        layout: Layout::General,
    };
    let used = Access {
        stages: Stages::COMPUTE,
        access: AccessFlags::SHADER_READ | AccessFlags::SHADER_WRITE,
        layout: Layout::General,
    };
    Command::Barrier {
        buffers: buffers
            .iter()
            .map(|&buffer| BufferBarrier {
                buffer,
                before: written,
                after: used,
            })
            .collect(),
        textures: Vec::new(),
    }
}
