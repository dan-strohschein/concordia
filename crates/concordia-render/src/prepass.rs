//! The camera prepass's normals target read back (M9 9.0b4): what GI techniques and the
//! `prepass_normals` view read, decoded for tests and tools.

use concordia_core::math::Vec2;

/// One frame's prepass target: per pixel, rows top to bottom.
#[derive(Debug, Clone, PartialEq)]
pub struct PrepassImage {
    /// Width.
    pub width: u32,
    /// Height.
    pub height: u32,
    /// The first closure's shading normal (world space, unit; +z where nothing was drawn).
    pub normals: Vec<[f32; 3]>,
    /// Its roughness.
    pub roughness: Vec<f32>,
    /// A surface was drawn there.
    pub covered: Vec<bool>,
    /// The prepass's device depth (reverse Z: 1 at the near plane, 0 where nothing was drawn;
    /// M21 21.71), empty when it wasn't read.
    pub depth: Vec<f32>,
    /// The target's bytes (`Rgba16Float`), to compare targets exactly.
    pub raw: Vec<u8>,
}

impl PrepassImage {
    /// Decodes a tightly packed `Rgba16Float` target of `width` × `height`, and its depth
    /// (`Depth32Float`, tightly packed; empty: none).
    pub(crate) fn decode(width: u32, height: u32, raw: Vec<u8>, depth: &[u8]) -> Self {
        let texels: Vec<[f32; 4]> = raw
            .as_chunks::<8>()
            .0
            .iter()
            .map(|t| {
                let half =
                    |k: usize| crate::motion::half_to_f32(u16::from_le_bytes([t[k], t[k + 1]]));
                [half(0), half(2), half(4), half(6)]
            })
            .collect();
        Self {
            width,
            height,
            normals: texels
                .iter()
                .map(|t| crate::gi::octa::decode(Vec2::new(t[0], t[1])).to_array())
                .collect(),
            roughness: texels.iter().map(|t| t[2]).collect(),
            covered: texels.iter().map(|t| t[3] > 0.5).collect(),
            depth: depth
                .as_chunks::<4>()
                .0
                .iter()
                .map(|b| f32::from_le_bytes(*b))
                .collect(),
            raw,
        }
    }
}
