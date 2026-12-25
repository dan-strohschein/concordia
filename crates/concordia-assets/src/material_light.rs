//! Custom lighting (M21 21.16, ADR-0441 6): a slab whose response to each light is its own
//! instead of its BSDF's. Godot's `light()` and the usual toon, rim and wrap terms are built in;
//! anything else is the material's light function (`light.diffuse` / `light.specular`, in its
//! shader graph or Slang). Ambient light, GI and bounces still see the slab's BSDF.

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::AssetRef;
use crate::material::{MaterialError, in_range};
use concordia_material_graph::{LIGHT_DIFFUSE, LIGHT_SPECULAR};

/// A slab's response to each light: per light, `diffuse × base colour × (1 − metallic) +
/// specular + rim`, all times the light's colour and attenuation as each term says.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[serde(default, deny_unknown_fields)]
pub struct LightModel {
    /// How diffuse light follows N·L.
    pub diffuse: LightDiffuse,
    /// The highlight.
    pub specular: LightSpecular,
    /// A rim term, brightest where the surface turns away from the camera.
    pub rim: Option<Rim>,
}

/// How a custom-lit slab's diffuse light follows the light (x = max(N·L, 0) × attenuation).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
pub enum LightDiffuse {
    /// x: the BSDF's own Lambert falloff.
    #[default]
    Lambert,
    /// Wrapped: max((N·L + wrap) / (1 + wrap), 0) × attenuation, lighting past the terminator.
    Wrap {
        /// How far past the terminator light reaches, 0..1.
        #[reflect(range(min = 0.0, max = 1.0))]
        wrap: f32,
    },
    /// Cel bands: x quantized to `bands` steps, each edge softened over `smoothness` of a band.
    Toon {
        /// Lit steps above black, 1..=16.
        #[reflect(range(min = 1.0, max = 16.0))]
        bands: u32,
        /// Edge softness, 0 (hard) ..1 (a whole band).
        #[reflect(range(min = 0.0, max = 1.0))]
        smoothness: f32,
    },
    /// A ramp texture's RGB read at u = x (v = 0.5; linear).
    Ramp {
        /// The ramp (left: unlit, right: fully lit).
        texture: AssetRef,
    },
    /// The material's light function's `light.diffuse`.
    Function,
    /// No diffuse light from lights.
    None,
    /// The slab's own diffuse: Lambert sharing energy with its specular lobe, as uncustomised
    /// (M21 21.100; a rim added to the standard surface).
    Standard,
    /// Burley's diffuse (Disney, SIGGRAPH 2012), brighter at grazing angles on rough surfaces
    /// and darker on smooth ones, as Godot's default `diffuse_burley` draws it (M21 21.110,
    /// ADR-0545): x × (1 + (F90 − 1)(1 − N·L)⁵)(1 + (F90 − 1)(1 − N·V)⁵), not sharing energy
    /// with the highlight.
    Burley,
}

/// A custom-lit slab's highlight.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
pub enum LightSpecular {
    /// The slab's own GGX lobe (its roughness, specular and metallic).
    #[default]
    Ggx,
    /// A hard-edged highlight: F0 where N·H passes 1 − `size`, its edge softened by `smoothness`.
    Toon {
        /// The highlight's size, 0..1.
        #[reflect(range(min = 0.0, max = 1.0))]
        size: f32,
        /// Edge softness, 0 (hard) ..1.
        #[reflect(range(min = 0.0, max = 1.0))]
        smoothness: f32,
    },
    /// The material's light function's `light.specular`.
    Function,
    /// No highlight.
    None,
}

/// A rim light: `strength` × (1 − N·V)^`power` × attenuation / π on the lit side (N·L > 0, not
/// scaled by it; M21 21.103, Godot's measured rim), tinted toward the base colour by `tint`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(default, deny_unknown_fields)]
pub struct Rim {
    /// Brightness, 0..64.
    #[reflect(range(min = 0.0, max = 64.0))]
    pub strength: f32,
    /// Falloff exponent (higher: thinner), 0..64; 0 is flat over the lit side (M21 21.119).
    #[reflect(range(min = 0.0, max = 64.0))]
    pub power: f32,
    /// How much the rim takes the base colour, 0 (white) ..1.
    #[reflect(range(min = 0.0, max = 1.0))]
    pub tint: f32,
}

impl Default for Rim {
    fn default() -> Self {
        Self {
            strength: 1.0,
            power: 4.0,
            tint: 0.5,
        }
    }
}

impl LightModel {
    /// The model lit wholly by a light function driving `targets` (Godot's `light()`): each of
    /// `light.diffuse` and `light.specular` it drives is `Function`, the other dark; `None`
    /// when it drives neither.
    pub fn by_function<'t>(targets: impl IntoIterator<Item = &'t str>) -> Option<Self> {
        let targets: Vec<&str> = targets.into_iter().collect();
        let (diffuse, specular) = (
            targets.contains(&LIGHT_DIFFUSE),
            targets.contains(&LIGHT_SPECULAR),
        );
        (diffuse || specular).then_some(Self {
            diffuse: match diffuse {
                true => LightDiffuse::Function,
                false => LightDiffuse::None,
            },
            specular: match specular {
                true => LightSpecular::Function,
                false => LightSpecular::None,
            },
            rim: None,
        })
    }

    /// The light function's drives it reads (`light.diffuse`, `light.specular`).
    pub fn function_targets(&self) -> Vec<&'static str> {
        let diffuse = (self.diffuse == LightDiffuse::Function).then_some(LIGHT_DIFFUSE);
        let specular = (self.specular == LightSpecular::Function).then_some(LIGHT_SPECULAR);
        diffuse.into_iter().chain(specular).collect()
    }

    /// The ramp texture, if any.
    pub fn ramp(&self) -> Option<&AssetRef> {
        match &self.diffuse {
            LightDiffuse::Ramp { texture } => Some(texture),
            _ => None,
        }
    }

    /// Checks ranges, as `<field>.light.<...>`.
    pub(crate) fn check_ranges(&self, field: &str) -> Result<(), MaterialError> {
        let at = |f: &str| format!("{field}.{f}");
        match self.diffuse {
            LightDiffuse::Wrap { wrap } => in_range(&at("diffuse.wrap"), wrap, 0.0, 1.0)?,
            LightDiffuse::Toon { bands, smoothness } => {
                in_range(&at("diffuse.bands"), bands as f32, 1.0, 16.0)?;
                in_range(&at("diffuse.smoothness"), smoothness, 0.0, 1.0)?;
            }
            _ => {}
        }
        if let LightSpecular::Toon { size, smoothness } = self.specular {
            in_range(&at("specular.size"), size, 0.0, 1.0)?;
            in_range(&at("specular.smoothness"), smoothness, 0.0, 1.0)?;
        }
        if let Some(r) = &self.rim {
            in_range(&at("rim.strength"), r.strength, 0.0, 64.0)?;
            in_range(&at("rim.power"), r.power, 0.0, 64.0)?;
            in_range(&at("rim.tint"), r.tint, 0.0, 1.0)?;
        }
        Ok(())
    }
}
