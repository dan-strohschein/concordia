//! The sun's shadow settings, as the renderer uses them.

pub use concordia_render_types::settings::{ShadowTechnique, SoftShadows, VsmSettings};

/// The sun's shadow settings a renderer runs with: the technique and `[render.vsm]`.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Shadows {
    /// `csm` or `vsm`.
    pub technique: ShadowTechnique,
    /// The virtual shadow maps' pool, levels and biases.
    pub vsm: VsmSettings,
}

/// `VsmParams.soft.w` (read by `vsm_local_smrt`): 0 for PCSS, else SMRT's rays in the
/// low byte and its steps in the next.
pub(crate) fn smrt_word(vsm: &VsmSettings) -> u32 {
    match vsm.soft_shadows {
        SoftShadows::pcss => 0,
        SoftShadows::smrt => u32::from(vsm.smrt_rays) | u32::from(vsm.smrt_steps) << 8,
    }
}
