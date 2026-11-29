//! Buffer, texture and heap descriptors, validated before reaching a backend.

use std::num::{NonZeroU32, NonZeroU64};

use crate::caps::SampleCount;
use crate::error::RhiError;
use crate::format::Format;

/// Largest buffer the RHI accepts (backends may allow less; see `RhiCaps::max_buffer_bytes`).
const MAX_BUFFER_BYTES: u64 = 1 << 36;
/// Largest texture dimension.
const MAX_TEXTURE_DIM: u32 = 16_384;
/// Largest side of a 3D texture the RHI accepts (backends may allow less; see
/// `RhiCaps::max_texture_3d`).
pub const MAX_TEXTURE_3D_DIM: u32 = 2048;
/// Bindless slots for 3D textures (their own index space; `bindless.slang`'s `tex3d` tables).
pub const BINDLESS_3D_CAPACITY: u32 = 1024;

/// A texture's shape (M9 9.0b3).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum TextureDimension {
    /// Width × height (and mips).
    #[default]
    D2,
    /// Width × height × depth (and mips): volumes such as distance-field bricks.
    D3,
}

bitflags::bitflags! {
    /// How a buffer is used.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    pub struct BufferUsage: u32 {
        /// Read or written by shaders (through the bindless table).
        const STORAGE = 1;
        /// Index buffer.
        const INDEX = 1 << 1;
        /// Indirect draw/dispatch arguments.
        const INDIRECT = 1 << 2;
        /// Copy source.
        const COPY_SRC = 1 << 3;
        /// Copy destination.
        const COPY_DST = 1 << 4;
        /// Gets a bindless index.
        const BINDLESS = 1 << 5;
        /// Vertices or indices an acceleration structure is built from (M4 4.8c).
        const ACCEL_INPUT = 1 << 6;
    }
}

bitflags::bitflags! {
    /// How a texture is used.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    pub struct TextureUsage: u32 {
        /// Sampled by shaders.
        const SAMPLED = 1;
        /// Written by shaders.
        const STORAGE = 1 << 1;
        /// Color or depth render target.
        const RENDER_TARGET = 1 << 2;
        /// Copy source.
        const COPY_SRC = 1 << 3;
        /// Copy destination.
        const COPY_DST = 1 << 4;
        /// Gets a bindless index.
        const BINDLESS = 1 << 5;
    }
}

/// Where buffer memory lives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MemoryLocation {
    /// GPU only (fastest for the GPU; not CPU-visible).
    GpuOnly,
    /// CPU writes, GPU reads (staging, per-frame data).
    Upload,
    /// GPU writes, CPU reads (readback).
    Readback,
}

/// A buffer to create.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BufferDesc {
    /// Size in bytes.
    pub size: NonZeroU64,
    /// Usage flags (at least one).
    pub usage: BufferUsage,
    /// Memory location.
    pub memory: MemoryLocation,
    /// Debug label.
    pub label: String,
}

impl BufferDesc {
    /// Checks the descriptor.
    pub fn validate(&self) -> Result<(), RhiError> {
        if self.usage.is_empty() {
            return Err(RhiError::invalid(
                "buffer desc",
                format!("{:?} has no usage", self.label),
            ));
        }
        if self.size.get() > MAX_BUFFER_BYTES {
            return Err(RhiError::invalid(
                "buffer desc",
                format!(
                    "{:?} is {} bytes; the limit is {MAX_BUFFER_BYTES}",
                    self.label, self.size
                ),
            ));
        }
        Ok(())
    }
}

/// A texture to create (2D unless `dimension` says otherwise).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextureDesc {
    /// Width in pixels.
    pub width: NonZeroU32,
    /// Height in pixels.
    pub height: NonZeroU32,
    /// Depth in pixels (1 for 2D textures).
    pub depth: NonZeroU32,
    /// 2D or 3D.
    pub dimension: TextureDimension,
    /// Mip levels (1 = no mips).
    pub mip_levels: NonZeroU32,
    /// MSAA samples (multisampled textures have one mip).
    pub samples: SampleCount,
    /// Pixel format.
    pub format: Format,
    /// Usage flags (at least one).
    pub usage: TextureUsage,
    /// Debug label.
    pub label: String,
}

impl Default for TextureDesc {
    /// A 1 × 1 sampled `Rgba8Unorm` 2D texture with one mip, for struct-update syntax.
    fn default() -> Self {
        Self {
            width: NonZeroU32::MIN,
            height: NonZeroU32::MIN,
            depth: NonZeroU32::MIN,
            dimension: TextureDimension::D2,
            mip_levels: NonZeroU32::MIN,
            samples: SampleCount::X1,
            format: Format::Rgba8Unorm,
            usage: TextureUsage::SAMPLED,
            label: String::new(),
        }
    }
}

impl TextureDesc {
    /// Width, height and depth of mip `mip` (each at least 1).
    pub fn mip_extent(&self, mip: u32) -> [u32; 3] {
        [self.width, self.height, self.depth].map(|side| (side.get() >> mip.min(31)).max(1))
    }

    /// Checks the descriptor.
    pub fn validate(&self) -> Result<(), RhiError> {
        let bad = |reason: String| {
            Err(RhiError::invalid(
                "texture desc",
                format!("{:?}: {reason}", self.label),
            ))
        };
        let (w, h, d) = (self.width.get(), self.height.get(), self.depth.get());
        if w > MAX_TEXTURE_DIM || h > MAX_TEXTURE_DIM {
            return bad(format!("{w}x{h} exceeds {MAX_TEXTURE_DIM}"));
        }
        if let Err(reason) = self.check_dimension() {
            return bad(reason);
        }
        let max_mips = 32 - w.max(h).max(d).leading_zeros();
        if self.mip_levels.get() > max_mips {
            return bad(format!(
                "{} mip levels for {w}x{h}x{d}; at most {max_mips}",
                self.mip_levels
            ));
        }
        if self.samples != SampleCount::X1 && self.mip_levels.get() != 1 {
            return bad("multisampled textures have exactly one mip level".into());
        }
        if self.usage.is_empty() {
            return bad("no usage".into());
        }
        if self.format.is_depth() && self.usage.contains(TextureUsage::STORAGE) {
            return bad("depth formats cannot be storage textures".into());
        }
        if self.samples != SampleCount::X1 && self.usage.contains(TextureUsage::STORAGE) {
            return bad("multisampled textures cannot be storage textures".into());
        }
        Ok(())
    }

    /// The rules of the texture's dimension: 2D has depth 1; 3D is single-sample, never a render
    /// target or a depth format, and within `MAX_TEXTURE_3D_DIM`.
    fn check_dimension(&self) -> Result<(), String> {
        let (w, h, d) = (self.width.get(), self.height.get(), self.depth.get());
        match self.dimension {
            TextureDimension::D2 if d != 1 => Err(format!("a 2D texture has depth 1, not {d}")),
            TextureDimension::D2 => Ok(()),
            TextureDimension::D3 => {
                if w.max(h).max(d) > MAX_TEXTURE_3D_DIM {
                    Err(format!(
                        "{w}x{h}x{d} exceeds {MAX_TEXTURE_3D_DIM} for a 3D texture"
                    ))
                } else if self.samples != SampleCount::X1 {
                    Err("3D textures are single-sample".into())
                } else if self.usage.contains(TextureUsage::RENDER_TARGET) {
                    Err("a 3D texture cannot be a render target".into())
                } else if self.format.is_depth() {
                    Err("a 3D texture cannot have a depth format".into())
                } else {
                    Ok(())
                }
            }
        }
    }
}

/// Memory for placed (aliased) resources.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeapDesc {
    /// Size in bytes.
    pub size: NonZeroU64,
    /// Debug label.
    pub label: String,
}
