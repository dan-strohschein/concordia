//! How finely a field is built.

use std::num::NonZeroU32;

use crate::SdfError;

/// Voxels along a field's longest side, at most.
pub const MAX_RESOLUTION: u32 = 512;
/// Levels a field has, at most (each halves the last's voxels).
pub const MAX_MIPS: u32 = 4;

/// A field's build settings (part of its cache key).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SdfSettings {
    /// Voxels along the mesh bounds' longest side at level 0 (1..=[`MAX_RESOLUTION`]).
    pub resolution: NonZeroU32,
    /// The narrow band's half width in voxels (1..=8): distances further out keep only the sign.
    pub band: u32,
    /// Levels, each with voxels twice the last's (1..=[`MAX_MIPS`]).
    pub mips: u32,
}

impl Default for SdfSettings {
    fn default() -> Self {
        Self {
            resolution: NonZeroU32::new(64).unwrap_or(NonZeroU32::MIN),
            band: 4,
            mips: 1,
        }
    }
}

impl SdfSettings {
    /// Refuses settings out of range.
    pub fn validate(&self) -> Result<(), SdfError> {
        if self.resolution.get() > MAX_RESOLUTION {
            return Err(SdfError::invalid(
                "resolution",
                format!("{} is over {MAX_RESOLUTION}", self.resolution),
            ));
        }
        if !(1..=8).contains(&self.band) {
            return Err(SdfError::invalid(
                "band",
                format!("{} is not 1..=8", self.band),
            ));
        }
        if !(1..=MAX_MIPS).contains(&self.mips) {
            return Err(SdfError::invalid(
                "mips",
                format!("{} is not 1..={MAX_MIPS}", self.mips),
            ));
        }
        Ok(())
    }

    /// The settings' bytes in a cache key.
    pub(crate) fn key_bytes(&self) -> [u8; 12] {
        let mut out = [0u8; 12];
        out[..4].copy_from_slice(&self.resolution.get().to_le_bytes());
        out[4..8].copy_from_slice(&self.band.to_le_bytes());
        out[8..].copy_from_slice(&self.mips.to_le_bytes());
        out
    }
}
