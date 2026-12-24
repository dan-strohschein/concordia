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
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, Reflect)]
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
    /// Hable's filmic curve (Uncharted 2), as Godot's Filmic: `white` is the input shown as 1.0.
    Filmic {
        /// The white point (clamped to `tonemap::FILMIC_WHITE`).
        #[reflect(range(min = 0.01, max = 1000.0))]
        white: f32,
    },
}

/// A view into the world (the entity's `Transform` places it; it looks down its -Z).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(category = "Rendering", default, validate = Self::validate)]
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
    /// Screen-space ambient occlusion on the sky and GI light (off by default; M21 21.99).
    #[serde(skip_serializing_if = "crate::ssao::AmbientOcclusion::is_off")]
    pub ambient_occlusion: crate::AmbientOcclusion,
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
            ambient_occlusion: crate::AmbientOcclusion::default(),
            priority: 0,
        }
    }
}

impl Camera {
    /// Multiplier from scene luminance to display: 1 / (1.2 · 2^(EV100 − compensation)) (Lagarde
    /// & de Rousiers 2014; compensation 0 is exactly 1 / (1.2 · 2^EV100)).
    pub fn exposure(&self) -> f32 {
        1.0 / (crate::EXPOSURE_CALIBRATION
            * 2f32.powf(self.exposure_ev100 - self.exposure.compensation))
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

    /// Refuses a projection or post setting the renderer can't draw, naming the field (ADR-0548).
    pub fn validate(&self) -> Result<(), String> {
        let text = |e: &dyn std::fmt::Display| e.to_string();
        self.projection.matrix(1.0).map_err(|e| text(&e))?;
        self.exposure.validate().map_err(|e| text(&e))?;
        self.bloom.validate().map_err(|e| text(&e))?;
        self.depth_of_field.validate().map_err(|e| text(&e))?;
        self.motion_blur.validate().map_err(|e| text(&e))?;
        self.grading.validate().map_err(|e| text(&e))?;
        self.lens.validate().map_err(|e| text(&e))?;
        self.ambient_occlusion.validate()
    }
}

/// Sun-like light shining along the entity's -Z.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(category = "Lighting", default, validate = Self::validate)]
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
    /// What share of it reaches GI, the specular highlights and the fog (M21 21.78).
    #[serde(skip_serializing_if = "concordia_reflect::is_default")]
    pub scales: LightScales,
}

impl DirectionalLight {
    /// Refuses cascade settings out of range, naming the field (ADR-0548).
    pub fn validate(&self) -> Result<(), String> {
        self.shadows
            .as_ref()
            .map_or(Ok(()), crate::CascadeSettings::validate)
            .map_err(|e| format!("shadows: {e}"))
    }
}

impl Default for DirectionalLight {
    fn default() -> Self {
        Self {
            color: [1.0; 3],
            illuminance_lux: 100_000.0,
            shadows: None,
            angular_radius: 0.0,
            scales: LightScales::default(),
        }
    }
}

/// How strongly a light feeds each lighting path, 1 each by default (M21 21.78): Unreal's
/// Indirect Lighting Intensity, Specular Scale and Volumetric Scattering Intensity; Godot's
/// `light_indirect_energy`, `light_specular` and `light_volumetric_fog_energy`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(default)]
#[serde(default, deny_unknown_fields)]
pub struct LightScales {
    /// Multiplier on its bounced (global illumination) light.
    #[reflect(range(min = 0.0, max = 16.0))]
    pub indirect: f32,
    /// Multiplier on its specular highlights.
    #[reflect(range(min = 0.0, max = 16.0))]
    pub specular: f32,
    /// Multiplier on the light it scatters in the fog volume.
    #[reflect(range(min = 0.0, max = 16.0))]
    pub volumetric: f32,
}

impl Default for LightScales {
    fn default() -> Self {
        Self {
            indirect: 1.0,
            specular: 1.0,
            volumetric: 1.0,
        }
    }
}

/// A local light's distance falloff exponent when none is set: inverse square (physical).
pub const INVERSE_SQUARE: f32 = 2.0;

/// Whether a falloff exponent is the default, inverse square (for `skip_serializing_if`).
fn is_inverse_square(exponent: &f32) -> bool {
    *exponent == INVERSE_SQUARE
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
    #[reflect(range(min = 0.0, max = 100000000.0))]
    pub intensity_lumens: f32,
    /// Distance where the light fades to zero (also its clustering bound).
    #[reflect(range(min = 0.01, max = 1000.0))]
    pub range: f32,
    /// Shadows on virtual shadow maps (M4 4.7c); `None`: unshadowed (the default).
    pub shadows: Option<crate::LocalShadowSettings>,
    /// Radius of the emitting sphere in metres (0: a point; softens shadows, M4 4.7d).
    #[reflect(range(min = 0.0, max = 5.0))]
    pub source_radius: f32,
    /// The power of distance its brightness falls by inside its range window (2: inverse
    /// square, physical; 0: even brightness to the window; Godot's attenuation; M21 21.78).
    #[reflect(range(min = 0.0, max = 16.0))]
    #[serde(skip_serializing_if = "is_inverse_square")]
    pub falloff_exponent: f32,
    /// What share of it reaches GI, the specular highlights and the fog (M21 21.78).
    #[serde(skip_serializing_if = "concordia_reflect::is_default")]
    pub scales: LightScales,
}

impl Default for PointLight {
    fn default() -> Self {
        Self {
            color: [1.0; 3],
            intensity_lumens: 800.0,
            range: 10.0,
            shadows: None,
            source_radius: 0.0,
            falloff_exponent: INVERSE_SQUARE,
            scales: LightScales::default(),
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
    #[reflect(range(min = 0.0, max = 100000000.0))]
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
    /// Godot's eased cone instead of the inner-to-outer one (M21 21.99): the light fades as
    /// 1 − t^this over the whole cone, t = (1 − cos θ) / (1 − cos outer) (`spot_angle_attenuation`;
    /// `inner_angle` unused). `None`: Unreal's smooth cone.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub angle_attenuation: Option<f32>,
    /// Shadows on virtual shadow maps (M4 4.7c); `None`: unshadowed (the default).
    pub shadows: Option<crate::LocalShadowSettings>,
    /// Radius of the emitting sphere in metres (0: a point; softens shadows, M4 4.7d).
    #[reflect(range(min = 0.0, max = 5.0))]
    pub source_radius: f32,
    /// The power of distance its brightness falls by inside its range window (2: inverse
    /// square, physical; 0: even brightness to the window; Godot's attenuation; M21 21.78).
    #[reflect(range(min = 0.0, max = 16.0))]
    #[serde(skip_serializing_if = "is_inverse_square")]
    pub falloff_exponent: f32,
    /// What share of it reaches GI, the specular highlights and the fog (M21 21.78).
    #[serde(skip_serializing_if = "concordia_reflect::is_default")]
    pub scales: LightScales,
}

impl Default for SpotLight {
    fn default() -> Self {
        Self {
            color: [1.0; 3],
            intensity_lumens: 800.0,
            range: 10.0,
            inner_angle: 0.3,
            outer_angle: 0.5,
            angle_attenuation: None,
            shadows: None,
            source_radius: 0.0,
            falloff_exponent: INVERSE_SQUARE,
            scales: LightScales::default(),
        }
    }
}

/// Sky light and background (the first one in the world is used): an HDR equirectangular
/// texture, a Sky-domain material (M21 21.17), or both (the material is drawn, the map lights).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(category = "Lighting", validate = Self::validate)]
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
