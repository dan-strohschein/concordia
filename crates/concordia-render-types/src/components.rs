//! Render components (reflected; they appear in `.scene.ron` and the inspector), shared by the
//! renderer and the path tracer.

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

/// How the camera projects (reverse-Z for both).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
pub enum Projection {
    /// Perspective with a vertical field of view in radians.
    Perspective {
        /// Vertical field of view (radians).
        fov_y: f32,
        /// Near plane distance (> 0).
        near: f32,
        /// Far plane distance (> near).
        far: f32,
    },
    /// Orthographic; `height` world units fill the image vertically.
    Orthographic {
        /// Visible height in world units.
        height: f32,
        /// Near plane distance (≥ 0).
        near: f32,
        /// Far plane distance (> near).
        far: f32,
    },
}

impl Default for Projection {
    fn default() -> Self {
        Self::Perspective {
            fov_y: 60f32.to_radians(),
            near: 0.1,
            far: 1000.0,
        }
    }
}

/// Multisample anti-aliasing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
pub enum Msaa {
    /// One sample per pixel.
    Off,
    /// Four samples per pixel.
    #[default]
    X4,
}

/// Maps HDR scene color to the display.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
pub enum Tonemap {
    /// AgX: filmic, hue-stable highlight roll-off (Godot 4.4+ offers the same curve).
    #[default]
    AgX,
    /// Khronos PBR Neutral: keeps base colors faithful, compresses only highlights.
    KhronosPbrNeutral,
    /// ACES fitted curve (Narkowicz): punchy contrast.
    AcesFitted,
    /// Clamp to [0, 1] (exact colors for tests and unlit UI-like scenes).
    Linear,
}

/// A view into the world (the entity's `Transform` places it; it looks down its -Z).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(category = "Rendering", default)]
#[serde(default, deny_unknown_fields)]
pub struct Camera {
    /// Projection.
    pub projection: Projection,
    /// Linear clear color (RGBA).
    #[reflect(widget = "color")]
    pub clear: [f32; 4],
    /// Anti-aliasing.
    pub msaa: Msaa,
    /// Exposure as EV100 (physical camera; 15 suits direct sunlight).
    #[reflect(range(min = -10.0, max = 30.0))]
    pub exposure_ev100: f32,
    /// Manual or auto exposure, and compensation (M16 16.2; auto by default since the gate, ADR-0345).
    pub exposure: crate::Exposure,
    /// Tone mapping.
    pub tonemap: Tonemap,
    /// Bloom (M16 16.1; on by default since the gate, ADR-0345).
    pub bloom: crate::Bloom,
    /// Depth of field (off by default; M16 16.4).
    pub depth_of_field: crate::DepthOfField,
    /// Motion blur (off by default; M16 16.5).
    pub motion_blur: crate::MotionBlur,
    /// Colour grading: white balance and corrections before the tonemapper, a LUT after it
    /// (the identity by default; M16 16.3b).
    pub grading: crate::Grading,
    /// Lens effects: vignette, chromatic aberration, grain and dirt (all off by default; M16
    /// 16.6).
    pub lens: crate::Lens,
    /// The highest priority camera is the default view.
    pub priority: i32,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            projection: Projection::default(),
            clear: [0.0, 0.0, 0.0, 1.0],
            msaa: Msaa::default(),
            exposure_ev100: 15.0,
            exposure: crate::Exposure::default(),
            tonemap: Tonemap::default(),
            bloom: crate::Bloom::default(),
            depth_of_field: crate::DepthOfField::default(),
            motion_blur: crate::MotionBlur::default(),
            grading: crate::Grading::default(),
            lens: crate::Lens::default(),
            priority: 0,
        }
    }
}

impl Camera {
    /// Multiplier from scene luminance to display: 1 / (1.2 · 2^(EV100 − compensation)) (Lagarde
    /// & de Rousiers 2014; compensation 0 is exactly 1 / (1.2 · 2^EV100)).
    pub fn exposure(&self) -> f32 {
        1.0 / (1.2 * 2f32.powf(self.exposure_ev100 - self.exposure.compensation))
    }

    /// The default camera pinned post-off (ADR-0345): what tests and scenes that compare
    /// radiometry build on, so the defaults' bloom and auto-exposure don't move their images.
    pub fn reference() -> Self {
        Self::default().post_off()
    }

    /// This camera pinned post-off (ADR-0345): bloom intensity 0 and Manual exposure with no
    /// compensation, the image every camera rendered before M16's flip.
    #[must_use]
    pub fn post_off(self) -> Self {
        Self {
            bloom: crate::Bloom {
                intensity: 0.0,
                ..self.bloom
            },
            exposure: crate::Exposure {
                mode: crate::ExposureMode::Manual,
                compensation: 0.0,
            },
            ..self
        }
    }
}

/// Sun-like light shining along the entity's -Z.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(category = "Lighting", default)]
#[serde(default, deny_unknown_fields)]
pub struct DirectionalLight {
    /// Linear color.
    #[reflect(widget = "color")]
    pub color: [f32; 3],
    /// Illuminance in lux (direct sunlight ≈ 100 000).
    #[reflect(range(min = 0.0, max = 200000.0))]
    pub illuminance_lux: f32,
    /// Cascaded shadows (off when absent; only the first directional light casts them).
    pub shadows: Option<crate::CascadeSettings>,
    /// Angular radius of the sun's disc in radians (0: a hard sun; the real sun ≈ 0.0047; M4 4.7d).
    #[serde(default)]
    #[reflect(range(min = 0.0, max = 0.2))]
    pub angular_radius: f32,
}

impl Default for DirectionalLight {
    fn default() -> Self {
        Self {
            color: [1.0; 3],
            illuminance_lux: 100_000.0,
            shadows: None,
            angular_radius: 0.0,
        }
    }
}

/// Omnidirectional light at the entity's position.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(category = "Lighting", default)]
#[serde(default, deny_unknown_fields)]
pub struct PointLight {
    /// Linear color.
    #[reflect(widget = "color")]
    pub color: [f32; 3],
    /// Luminous power in lumens (a 60 W bulb ≈ 800).
    #[reflect(range(min = 0.0, max = 1000000.0))]
    pub intensity_lumens: f32,
    /// Distance where the light fades to zero (also its clustering bound).
    #[reflect(range(min = 0.01, max = 1000.0))]
    pub range: f32,
    /// Shadows on virtual shadow maps (M4 4.7c); `None`: unshadowed (the default).
    pub shadows: Option<crate::LocalShadowSettings>,
    /// Radius of the emitting sphere in metres (0: a point; softens shadows, M4 4.7d).
    #[reflect(range(min = 0.0, max = 5.0))]
    pub source_radius: f32,
}

impl Default for PointLight {
    fn default() -> Self {
        Self {
            color: [1.0; 3],
            intensity_lumens: 800.0,
            range: 10.0,
            shadows: None,
            source_radius: 0.0,
        }
    }
}

/// Cone light along the entity's -Z.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(category = "Lighting", default)]
#[serde(default, deny_unknown_fields)]
pub struct SpotLight {
    /// Linear color.
    #[reflect(widget = "color")]
    pub color: [f32; 3],
    /// Luminous power in lumens (as if unshielded; the cone does not concentrate it).
    #[reflect(range(min = 0.0, max = 1000000.0))]
    pub intensity_lumens: f32,
    /// Distance where the light fades to zero.
    #[reflect(range(min = 0.01, max = 1000.0))]
    pub range: f32,
    /// Half-angle (radians) of full intensity.
    #[reflect(range(min = 0.0, max = 1.57))]
    pub inner_angle: f32,
    /// Half-angle (radians) where the light reaches zero (≥ inner).
    #[reflect(range(min = 0.0, max = 1.57))]
    pub outer_angle: f32,
    /// Shadows on virtual shadow maps (M4 4.7c); `None`: unshadowed (the default).
    pub shadows: Option<crate::LocalShadowSettings>,
    /// Radius of the emitting sphere in metres (0: a point; softens shadows, M4 4.7d).
    #[reflect(range(min = 0.0, max = 5.0))]
    pub source_radius: f32,
}

impl Default for SpotLight {
    fn default() -> Self {
        Self {
            color: [1.0; 3],
            intensity_lumens: 800.0,
            range: 10.0,
            inner_angle: 0.3,
            outer_angle: 0.5,
            shadows: None,
            source_radius: 0.0,
        }
    }
}

/// Sky light and background (the first one in the world is used): an HDR equirectangular
/// texture, a Sky-domain material (M21 21.17), or both (the material is drawn, the map lights).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(category = "Lighting")]
#[serde(deny_unknown_fields)]
pub struct Environment {
    /// HDR equirectangular texture (an imported `.hdr`); left out (`builtin:texture/black`) with a
    /// sky material, which then lights the scene too.
    #[serde(default = "no_map", skip_serializing_if = "is_no_map")]
    pub map: concordia_assets::AssetRef,
    /// A Sky-domain material: the sky's radiance toward each view direction, drawn behind
    /// everything and captured into the sky light when `map` is left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material: Option<concordia_assets::AssetRef>,
    /// Radiance multiplier (nits per texel unit; exposure applies as for lights).
    #[serde(default = "one")]
    #[reflect(range(min = 0.0, max = 1000000.0))]
    pub intensity: f32,
    /// Draw the sky behind everything.
    #[serde(default = "yes")]
    pub skybox: bool,
    /// A solid background radiance drawn instead of the sky (linear RGB per unit of `intensity`;
    /// Godot's Custom Color background, Unreal's scene without a sky sphere; M21 21.44). The sky
    /// still lights the scene; `skybox` off shows the camera's clear colour instead.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<[f32; 3]>,
    /// Ambient light apart from the sky (M21 21.44): its source, intensity, tint, a flat colour
    /// and a lower hemisphere.
    #[serde(default, skip_serializing_if = "crate::AmbientLight::is_default")]
    pub ambient: crate::AmbientLight,
}

impl Environment {
    /// The equirect lighting the scene, if one is named (`None`: the sky material is captured).
    pub fn lighting_map(&self) -> Option<&concordia_assets::AssetRef> {
        (!is_no_map(&self.map) || self.material.is_none()).then_some(&self.map)
    }

    /// An environment drawn and lit by Sky-domain material `material` alone.
    pub fn of_sky(material: concordia_assets::AssetRef, intensity: f32, skybox: bool) -> Self {
        Self {
            map: no_map(),
            material: Some(material),
            intensity,
            skybox,
            background: None,
            ambient: crate::AmbientLight::default(),
        }
    }

    /// The sky material drawn behind everything, if any.
    pub fn sky_material(&self) -> Option<&concordia_assets::AssetRef> {
        self.material.as_ref()
    }

    /// Refuses an intensity, background or ambient light out of range, naming the field.
    pub fn validate(&self) -> Result<(), String> {
        if !(self.intensity.is_finite() && (0.0..=1.0e6).contains(&self.intensity)) {
            return Err(format!(
                "environment intensity {} must be in 0..=1000000",
                self.intensity
            ));
        }
        if let Some(c) = self
            .background
            .filter(|c| !c.iter().all(|v| v.is_finite() && *v >= 0.0))
        {
            return Err(format!(
                "environment background {c:?} must be non-negative and finite"
            ));
        }
        self.ambient.validate()
    }
}

/// The map an environment leaves out (black: it lights nothing).
fn no_map() -> concordia_assets::AssetRef {
    concordia_assets::AssetRef::Builtin {
        kind: "texture".into(),
        name: "black".into(),
    }
}

fn is_no_map(map: &concordia_assets::AssetRef) -> bool {
    *map == no_map()
}

fn one() -> f32 {
    1.0
}

fn yes() -> bool {
    true
}
