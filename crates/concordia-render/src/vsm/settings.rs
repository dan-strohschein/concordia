//! `[render] shadows` and `[render.vsm]`.

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

/// Which shadow technique the sun uses (`[render] shadows`).
#[allow(non_camel_case_types)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum ShadowTechnique {
    /// Cascaded shadow maps (M1).
    #[default]
    csm,
    /// Virtual shadow maps (falls back to `csm` where the device can't run them).
    vsm,
}

/// How sized lights' soft shadows are sampled (`[render.vsm] soft_shadows`; M10 10.4, ADR-0222).
#[allow(non_camel_case_types)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum SoftShadows {
    /// Percentage-closer soft shadows (M4 4.7d): the default and the low tier.
    #[default]
    pcss,
    /// Shadow-map ray tracing: rays toward points on a sized local light marched through the
    /// stored depth (the sun keeps PCSS).
    smrt,
}

/// The sun's shadow settings a renderer runs with: the technique and `[render.vsm]`.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Shadows {
    /// `csm` or `vsm`.
    pub technique: ShadowTechnique,
    /// The virtual shadow maps' pool, levels and biases.
    pub vsm: VsmSettings,
}

/// `[render.vsm]`: the virtual shadow maps' sizes and biases (validated when read).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "RawVsm", into = "RawVsm")]
pub struct VsmSettings {
    /// Physical pages (128² texels, 64 KB each), 64..=16 384.
    pub pool_pages: u32,
    /// Clipmap levels, 1..=24.
    pub levels: u8,
    /// Level offset, −4..=4: −1 finer, +1 coarser. −1 by default: two texels per pixel across, so
    /// the light's PCF kernel (three texels or more) stays within about a pixel (4.7a's reference
    /// test: FLIP 0.0149 against 0.0241 at 0 on `sun_courtyard_iso`).
    pub resolution_bias: f32,
    /// Distance the coarse floor covers in metres, (0, 100 000].
    pub max_distance: f32,
    /// Receiver depth bias in shadow texels, 0..=10.
    pub depth_bias: f32,
    /// Receiver offset along the normal in shadow texels, 0..=10.
    pub normal_bias: f32,
    /// Frames an unrequested page is kept before it is freed, 0..=255 (M4 4.7b).
    pub keep_frames: u8,
    /// Keep pages across frames; off redraws every page every frame (the oracle).
    pub cache: bool,
    /// Shadowed spot and point lights given virtual shadow maps per frame, 0..=64 (M4 4.7c).
    pub max_local_lights: u8,
    /// Samples of a sized light's soft shadow (blocker search and filter each), 1..=64 (M4 4.7d).
    pub soft_samples: u8,
    /// Views keeping their own page table over the shared pool, 1..=16 (M10 10.6); a view beyond
    /// them takes the least recently drawn view's table.
    pub views: u8,
    /// How sized local lights' soft shadows are sampled: `pcss` (default) or `smrt` (M10 10.4).
    pub soft_shadows: SoftShadows,
    /// SMRT's rays per pixel and light, 1..=16.
    pub smrt_rays: u8,
    /// SMRT's steps along each ray, 1..=32.
    pub smrt_steps: u8,
}

impl VsmSettings {
    /// Checks every field's range (as reading `[render.vsm]` does).
    pub fn validate(&self) -> Result<(), String> {
        Self::try_from(RawVsm::from(*self)).map(|_| ())
    }

    /// `VsmParams.soft.w` (read by `vsm_local_smrt`): 0 for PCSS, else SMRT's rays in the
    /// low byte and its steps in the next.
    pub(crate) fn smrt_word(&self) -> u32 {
        match self.soft_shadows {
            SoftShadows::pcss => 0,
            SoftShadows::smrt => u32::from(self.smrt_rays) | u32::from(self.smrt_steps) << 8,
        }
    }
}

impl Default for VsmSettings {
    fn default() -> Self {
        Self {
            pool_pages: 4096,
            levels: 16,
            resolution_bias: -1.0,
            max_distance: 1000.0,
            depth_bias: 1.0,
            normal_bias: 1.0,
            keep_frames: 60,
            cache: true,
            max_local_lights: 64,
            soft_samples: 16,
            views: 2,
            soft_shadows: SoftShadows::pcss,
            smrt_rays: 8,
            smrt_steps: 8,
        }
    }
}

/// `[render.vsm]` as written, before validation.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct RawVsm {
    pool_pages: u32,
    levels: u8,
    resolution_bias: f32,
    max_distance: f32,
    depth_bias: f32,
    normal_bias: f32,
    keep_frames: u32,
    cache: bool,
    max_local_lights: u32,
    soft_samples: u32,
    views: u32,
    soft_shadows: SoftShadows,
    smrt_rays: u32,
    smrt_steps: u32,
}

impl Default for RawVsm {
    fn default() -> Self {
        VsmSettings::default().into()
    }
}

impl From<VsmSettings> for RawVsm {
    fn from(s: VsmSettings) -> Self {
        Self {
            pool_pages: s.pool_pages,
            levels: s.levels,
            resolution_bias: s.resolution_bias,
            max_distance: s.max_distance,
            depth_bias: s.depth_bias,
            normal_bias: s.normal_bias,
            keep_frames: u32::from(s.keep_frames),
            cache: s.cache,
            max_local_lights: u32::from(s.max_local_lights),
            soft_samples: u32::from(s.soft_samples),
            views: u32::from(s.views),
            soft_shadows: s.soft_shadows,
            smrt_rays: u32::from(s.smrt_rays),
            smrt_steps: u32::from(s.smrt_steps),
        }
    }
}

impl TryFrom<RawVsm> for VsmSettings {
    type Error = String;

    fn try_from(r: RawVsm) -> Result<Self, String> {
        within("pool_pages", f64::from(r.pool_pages), 64.0, 16_384.0)?;
        within("levels", f64::from(r.levels), 1.0, 24.0)?;
        within("resolution_bias", f64::from(r.resolution_bias), -4.0, 4.0)?;
        within("depth_bias", f64::from(r.depth_bias), 0.0, 10.0)?;
        within("normal_bias", f64::from(r.normal_bias), 0.0, 10.0)?;
        within("keep_frames", f64::from(r.keep_frames), 0.0, 255.0)?;
        within("max_local_lights", f64::from(r.max_local_lights), 0.0, 64.0)?;
        within("soft_samples", f64::from(r.soft_samples), 1.0, 64.0)?;
        within("views", f64::from(r.views), 1.0, 16.0)?;
        within("smrt_rays", f64::from(r.smrt_rays), 1.0, 16.0)?;
        within("smrt_steps", f64::from(r.smrt_steps), 1.0, 32.0)?;
        if !(r.max_distance > 0.0 && r.max_distance <= 100_000.0) {
            return Err(format!(
                "max_distance must be in (0, 100000], not {}",
                r.max_distance
            ));
        }
        Ok(Self {
            pool_pages: r.pool_pages,
            levels: r.levels,
            resolution_bias: r.resolution_bias,
            max_distance: r.max_distance,
            depth_bias: r.depth_bias,
            normal_bias: r.normal_bias,
            keep_frames: r.keep_frames as u8,
            cache: r.cache,
            max_local_lights: r.max_local_lights as u8,
            soft_samples: r.soft_samples as u8,
            views: r.views as u8,
            soft_shadows: r.soft_shadows,
            smrt_rays: r.smrt_rays as u8,
            smrt_steps: r.smrt_steps as u8,
        })
    }
}

/// `value` lies in `lo..=hi` (NaN does not).
fn within(key: &str, value: f64, lo: f64, hi: f64) -> Result<(), String> {
    match (lo..=hi).contains(&value) {
        true => Ok(()),
        false => Err(format!("{key} must be {lo}..={hi}, not {value}")),
    }
}
