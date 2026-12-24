//! Exponential height fog (M21 21.44, ADR-0459): Unreal's Exponential Height Fog beside the
//! froxel medium (`Fog`). Density falls exponentially above `base_height`; the fog starts
//! `start_distance` from the eye, its opacity is capped at `max_opacity`, and it mixes the scene
//! toward an inscattered colour brightened toward the sun. Godot's depth fog (`fog_depth_begin`,
//! `fog_depth_end`, `fog_depth_curve`) is the [`FogFalloff::Depth`] mode. M21 21.99 adds Godot's
//! ground layer (`fog_height`, `fog_height_density`), the sky-colour blend (Godot's
//! `fog_aerial_perspective`; Unreal's sky-lit inscattering) and the froxel volume's own reach and
//! sky affect. `height_fog.slang` in `concordia-shaders` is its shader twin.

use concordia_core::math::Vec3;
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::Fog;

/// How height fog's opacity grows with distance.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
pub enum FogFalloff {
    /// Beer–Lambert over the exponential height density (Unreal's Exponential Height Fog).
    Exponential,
    /// Godot's depth fog: `max_opacity · ((d − begin) / (end − begin))^curve`, clamped.
    Depth {
        /// Where it begins, in metres from the eye.
        begin: f32,
        /// Where it reaches `max_opacity`, in metres (> begin).
        end: f32,
        /// The curve's exponent (1: linear).
        curve: f32,
    },
}

/// Height fog for the whole world (the first one is used).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(category = "Lighting", default, validate = Self::validate)]
#[serde(default, deny_unknown_fields)]
pub struct HeightFog {
    /// Extinction per metre at `base_height` (Unreal's Fog Density; Godot's `fog_density`).
    #[reflect(range(min = 0.0, max = 10.0))]
    pub density: f32,
    /// Density falls by e every 1 / this many metres up (0: the same everywhere).
    #[reflect(range(min = 0.0, max = 10.0))]
    pub height_falloff: f32,
    /// The height where density is `density`, in metres.
    pub base_height: f32,
    /// Linear colour of the light the fog scatters toward the eye (Unreal's Fog Inscattering
    /// Color; Godot's `fog_light_color`).
    #[reflect(widget = "color")]
    pub inscattering_color: [f32; 3],
    /// Its luminance in nits per colour unit (exposure applies as for lights).
    #[reflect(range(min = 0.0, max = 1000000.0))]
    pub intensity: f32,
    /// Extra light toward the first directional light, in nits (linear RGB; Unreal's Directional
    /// Inscattering Color; Godot's `fog_sun_scatter`).
    #[reflect(widget = "color")]
    pub directional_inscattering: [f32; 3],
    /// How tightly it gathers round the sun: `max(0, view · to_sun)^exponent`.
    #[reflect(range(min = 2.0, max = 64.0))]
    pub directional_exponent: f32,
    /// No fog nearer than this, in metres from the eye.
    #[reflect(range(min = 0.0, max = 100000.0))]
    pub start_distance: f32,
    /// The most the fog hides, 0..=1 (Unreal's Fog Max Opacity).
    #[reflect(range(min = 0.0, max = 1.0))]
    pub max_opacity: f32,
    /// How much of the fog the sky and background take, 0..=1 (Godot's `fog_sky_affect`).
    #[reflect(range(min = 0.0, max = 1.0))]
    pub sky_affect: f32,
    /// Exponential (Unreal) or depth (Godot) falloff.
    pub falloff: FogFalloff,
    /// Draw the world's `Fog` medium in the froxel volume (Unreal's `bEnableVolumetricFog`;
    /// Godot's `volumetric_fog_enabled`); within its reach the volume replaces this fog.
    pub volumetric: bool,
    /// Godot's ground layer (M21 21.99): the height below which the fog thickens (`fog_height`).
    #[serde(skip_serializing_if = "concordia_reflect::is_default")]
    pub ground_height: f32,
    /// Its density per metre below `ground_height`: a point there is hidden by
    /// 1 − e^((y − ground_height) · this), whatever its distance; negative thickens above (Godot's
    /// `fog_height_density`). 0: no ground layer. The fog shows the larger of it and the distance fog.
    #[reflect(range(min = -10.0, max = 10.0))]
    #[serde(skip_serializing_if = "concordia_reflect::is_default")]
    pub ground_density: f32,
    /// How much of the inscattered colour is the sky's own along the view (Godot's
    /// `fog_aerial_perspective`; Unreal's sky-lit inscattering), 0..=1 (M21 21.99).
    #[reflect(range(min = 0.0, max = 1.0))]
    #[serde(skip_serializing_if = "concordia_reflect::is_default")]
    pub sky_color_blend: f32,
    /// The froxel volume's reach in metres (Unreal's Volumetric Fog View Distance; Godot's
    /// `volumetric_fog_length`); `None`: the project's `[render.fog] max_distance` (M21 21.99).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub volumetric_distance: Option<f32>,
    /// How much of the froxel volume the sky and background take, 0..=1 (Godot's
    /// `volumetric_fog_sky_affect`; M21 21.99).
    #[reflect(range(min = 0.0, max = 1.0))]
    #[serde(skip_serializing_if = "concordia_reflect::is_one")]
    pub volumetric_sky_affect: f32,
}

impl Default for HeightFog {
    fn default() -> Self {
        Self {
            density: 0.02,
            height_falloff: 0.2,
            base_height: 0.0,
            inscattering_color: [0.447, 0.638, 1.0],
            intensity: 1000.0,
            directional_inscattering: [0.0; 3],
            directional_exponent: 4.0,
            start_distance: 0.0,
            max_opacity: 1.0,
            sky_affect: 1.0,
            falloff: FogFalloff::Exponential,
            volumetric: false,
            ground_height: 0.0,
            ground_density: 0.0,
            sky_color_blend: 0.0,
            volumetric_distance: None,
            volumetric_sky_affect: 1.0,
        }
    }
}

/// What one view ray sees of the fog: how much it hides and the light it adds (before exposure).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FogSample {
    /// The fraction of what lies behind that is hidden, 0..=1.
    pub opacity: f32,
    /// The inscattered luminance the hidden part is replaced by (nits, linear RGB).
    pub color: Vec3,
}

impl FogSample {
    /// `scene` seen through the fog (any units, as long as `color` is in the same ones).
    pub fn apply(&self, scene: Vec3) -> Vec3 {
        scene * (1.0 - self.opacity) + self.color * self.opacity
    }
}

impl HeightFog {
    /// Refuses values out of range, naming the field.
    pub fn validate(&self) -> Result<(), String> {
        let within = |v: f32, lo: f32, hi: f32| v.is_finite() && (lo..=hi).contains(&v);
        let fields = [
            ("density", self.density, 0.0, 10.0),
            ("height_falloff", self.height_falloff, 0.0, 10.0),
            ("intensity", self.intensity, 0.0, 1.0e6),
            ("directional_exponent", self.directional_exponent, 2.0, 64.0),
            ("start_distance", self.start_distance, 0.0, 1.0e5),
            ("max_opacity", self.max_opacity, 0.0, 1.0),
            ("sky_affect", self.sky_affect, 0.0, 1.0),
            ("ground_density", self.ground_density, -10.0, 10.0),
            ("sky_color_blend", self.sky_color_blend, 0.0, 1.0),
            (
                "volumetric_sky_affect",
                self.volumetric_sky_affect,
                0.0,
                1.0,
            ),
            (
                "volumetric_distance",
                self.volumetric_distance.unwrap_or(1.0),
                0.1,
                1.0e5,
            ),
        ];
        if let Some((name, v, lo, hi)) = fields.iter().find(|f| !within(f.1, f.2, f.3)) {
            return Err(format!("height fog {name} {v} must be in {lo}..={hi}"));
        }
        if let Some((name, v)) = [
            ("base_height", self.base_height),
            ("ground_height", self.ground_height),
        ]
        .into_iter()
        .find(|(_, v)| !v.is_finite())
        {
            return Err(format!("height fog {name} {v} must be finite"));
        }
        let colors = [
            ("inscattering_color", self.inscattering_color, 1.0e3),
            (
                "directional_inscattering",
                self.directional_inscattering,
                1.0e6,
            ),
        ];
        if let Some((name, c, _)) = colors
            .iter()
            .find(|(_, c, hi)| !c.iter().all(|&v| within(v, 0.0, *hi)))
        {
            return Err(format!(
                "height fog {name} {c:?} must be non-negative and finite"
            ));
        }
        match self.falloff {
            FogFalloff::Exponential => Ok(()),
            FogFalloff::Depth { begin, end, curve } => {
                let ok = within(begin, 0.0, 1.0e6)
                    && within(end, 0.0, 1.0e6)
                    && end > begin
                    && within(curve, 0.01, 64.0);
                ok.then_some(()).ok_or_else(|| {
                    format!(
                        "height fog depth falloff begin {begin}, end {end}, curve {curve}: \
                         need 0 <= begin < end and curve in 0.01..=64"
                    )
                })
            }
        }
    }

    /// Extinction per metre at `height` (exponential falloff).
    pub fn density_at(&self, height: f32) -> f32 {
        self.medium().extinction_at(height)
    }

    /// The fraction hidden at `distance` metres from `eye` along unit `dir` (infinite: the sky).
    pub fn opacity(&self, eye: Vec3, dir: Vec3, distance: f32) -> f32 {
        self.opacity_from(eye, dir, distance, self.start_distance)
    }

    /// [`Self::opacity`] with the fog starting `start` metres out (the froxel volume's reach
    /// when it replaces the near fog): the larger of the distance fog and, short of the sky,
    /// the ground layer at the point seen.
    pub fn opacity_from(&self, eye: Vec3, dir: Vec3, distance: f32, start: f32) -> f32 {
        let start = start.max(self.start_distance);
        if distance <= start {
            return 0.0;
        }
        let ground = match distance.is_finite() {
            true => self.ground_opacity((eye + dir * distance).y),
            false => 0.0,
        };
        self.distance_opacity(eye, dir, distance, start).max(ground)
    }

    /// The ground layer's opacity at a point `height` metres up (M21 21.99): 1 − e^((y − h)·ρ),
    /// zero where that exponent is positive or the layer is off.
    pub fn ground_opacity(&self, height: f32) -> f32 {
        if self.ground_density == 0.0 {
            return 0.0;
        }
        let exponent = ((height - self.ground_height) * self.ground_density).min(0.0);
        (1.0 - exponent.exp()).clamp(0.0, 1.0)
    }

    /// The distance fog's opacity from `start` out (exponential or depth).
    fn distance_opacity(&self, eye: Vec3, dir: Vec3, distance: f32, start: f32) -> f32 {
        let raw = match self.falloff {
            FogFalloff::Exponential => {
                let depth = self
                    .medium()
                    .optical_depth(eye + dir * start, dir, distance - start);
                1.0 - (-depth).exp()
            }
            FogFalloff::Depth { begin, end, curve } => {
                let t = ((distance - begin) / (end - begin)).clamp(0.0, 1.0);
                t.powf(curve)
            }
        };
        let cap = match self.falloff {
            FogFalloff::Exponential => self.max_opacity,
            FogFalloff::Depth { .. } => 1.0,
        };
        (raw * self.weight()).min(cap).clamp(0.0, 1.0)
    }

    /// The inscattered luminance along unit `dir` (nits), brightened toward unit `to_sun`.
    pub fn inscattering(&self, dir: Vec3, to_sun: Option<Vec3>) -> Vec3 {
        let base = Vec3::from_array(self.inscattering_color) * self.intensity;
        let sun = to_sun.map_or(0.0, |s| dir.dot(s).max(0.0).powf(self.directional_exponent));
        base + Vec3::from_array(self.directional_inscattering) * sun
    }

    /// [`Self::inscattering`] with `sky_color_blend` of it the sky's radiance `sky` along the
    /// view (nits; M21 21.99, aerial perspective).
    pub fn inscattering_with_sky(&self, dir: Vec3, to_sun: Option<Vec3>, sky: Vec3) -> Vec3 {
        let own = self.inscattering(dir, to_sun);
        own + (sky - own) * self.sky_color_blend
    }

    /// What a view ray from `eye` along unit `dir` sees over `distance` metres (infinite: the
    /// sky, scaled by `sky_affect`), the fog starting at least `start` out, `to_sun` toward the
    /// sun, and `sky` the sky's radiance along `dir` (what `sky_color_blend` blends toward).
    pub fn sample(
        &self,
        eye: Vec3,
        dir: Vec3,
        distance: f32,
        (start, to_sun, sky): (f32, Option<Vec3>, Vec3),
    ) -> FogSample {
        let share = if distance.is_finite() {
            1.0
        } else {
            self.sky_affect
        };
        FogSample {
            opacity: self.opacity_from(eye, dir, distance, start) * share,
            color: self.inscattering_with_sky(dir, to_sun, sky),
        }
    }

    /// The froxel medium this fog's density defines (albedo and phase unused).
    fn medium(&self) -> Fog {
        Fog {
            density: self.density,
            height_falloff: self.height_falloff,
            base_height: self.base_height,
            ..Fog::default()
        }
    }

    /// The depth mode's opacity scale: `max_opacity` (Godot's `fog_density` in depth mode).
    fn weight(&self) -> f32 {
        match self.falloff {
            FogFalloff::Exponential => 1.0,
            FogFalloff::Depth { .. } => self.max_opacity,
        }
    }
}

/// The froxel medium a world draws: its `Fog`, unless its `HeightFog` turns volumetric fog off.
pub fn volumetric_fog<'a>(fog: Option<&'a Fog>, height: Option<&HeightFog>) -> Option<&'a Fog> {
    fog.filter(|_| height.is_none_or(|h| h.volumetric))
}
