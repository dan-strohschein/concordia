//! The froxel volume's settings (`[render.fog]`; M9 9.8a2). The medium itself is the scene's `Fog`
//! component; these say how finely it is rendered.

use serde::{Deserialize, Serialize};

use super::SettingsError;
use crate::HeightFog;

/// Froxels across, down and deep at most.
pub const MAX_FOG_GRID: u32 = 256;

/// How the froxel volume renders fog (`[render.fog]`; validated when read).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "RawFogSettings", into = "RawFogSettings")]
pub struct FogSettings {
    /// Render a world's `Fog` (off: it is ignored).
    pub enabled: bool,
    /// Froxels across the view, down it and in depth (each 1..=256, depth at least 2).
    pub grid: [u32; 3],
    /// How far from the camera the volume reaches, in metres (beyond, the last slice applies).
    pub max_distance: f32,
}

impl Default for FogSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            grid: [160, 90, 64],
            max_distance: 100.0,
        }
    }
}

impl FogSettings {
    /// Refuses values out of range.
    pub fn validate(&self) -> Result<(), SettingsError> {
        let bad = |m: String| Err(SettingsError(format!("[render.fog] {m}")));
        let [x, y, z] = self.grid;
        if !(1..=MAX_FOG_GRID).contains(&x)
            || !(1..=MAX_FOG_GRID).contains(&y)
            || !(2..=MAX_FOG_GRID).contains(&z)
        {
            return bad(format!(
                "grid {:?} must be 1..={MAX_FOG_GRID} across and down and 2..={MAX_FOG_GRID} deep",
                self.grid
            ));
        }
        if !(self.max_distance.is_finite() && (0.1..=100_000.0).contains(&self.max_distance)) {
            return bad(format!(
                "max_distance {} must be in 0.1..=100000",
                self.max_distance
            ));
        }
        Ok(())
    }

    /// These settings with the world's height fog's own reach (M21 21.99, Unreal's Volumetric
    /// Fog View Distance), when it sets a valid one.
    pub fn for_world(self, fog: Option<&HeightFog>) -> Self {
        let reach = fog
            .and_then(|f| f.volumetric_distance)
            .filter(|d| d.is_finite() && (0.1..=100_000.0).contains(d));
        Self {
            max_distance: reach.unwrap_or(self.max_distance),
            ..self
        }
    }
}

/// `[render.fog]` as written, before validation.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct RawFogSettings {
    enabled: bool,
    grid: [u32; 3],
    max_distance: f32,
}

impl Default for RawFogSettings {
    fn default() -> Self {
        FogSettings::default().into()
    }
}

impl From<FogSettings> for RawFogSettings {
    fn from(s: FogSettings) -> Self {
        Self {
            enabled: s.enabled,
            grid: s.grid,
            max_distance: s.max_distance,
        }
    }
}

impl TryFrom<RawFogSettings> for FogSettings {
    type Error = String;

    fn try_from(r: RawFogSettings) -> Result<Self, String> {
        let s = Self {
            enabled: r.enabled,
            grid: r.grid,
            max_distance: r.max_distance,
        };
        s.validate().map_err(|e| e.to_string())?;
        Ok(s)
    }
}
