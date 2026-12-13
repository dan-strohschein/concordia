//! Exponential height fog (M21 21.44, ADR-0459): Unreal's Exponential Height Fog beside the
//! froxel medium (`Fog`). Density falls exponentially above `base_height`; the fog starts
//! `start_distance` from the eye, its opacity is capped at `max_opacity`, and it mixes the scene
//! toward an inscattered colour brightened toward the sun. Godot's depth fog (`fog_depth_begin`,
//! `fog_depth_end`, `fog_depth_curve`) is the [`FogFalloff::Depth`] mode. `height_fog.slang` in
//! `concordia-shaders` is its shader twin.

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
#[reflect(category = "Lighting", default)]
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
        ];
        if let Some((name, v, lo, hi)) = fields.iter().find(|f| !within(f.1, f.2, f.3)) {
            return Err(format!("height fog {name} {v} must be in {lo}..={hi}"));
        }
        if !self.base_height.is_finite() {
            return Err(format!(
                "height fog base_height {} must be finite",
                self.base_height
            ));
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
    /// when it replaces the near fog).
    pub fn opacity_from(&self, eye: Vec3, dir: Vec3, distance: f32, start: f32) -> f32 {
        let start = start.max(self.start_distance);
        if distance <= start {
            return 0.0;
        }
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

    /// What a view ray from `eye` along unit `dir` sees over `distance` metres (infinite: the
    /// sky, scaled by `sky_affect`), the fog starting at least `start` out.
    pub fn sample(
        &self,
        eye: Vec3,
        dir: Vec3,
        distance: f32,
        start: f32,
        to_sun: Option<Vec3>,
    ) -> FogSample {
        let sky = if distance.is_finite() {
            1.0
        } else {
            self.sky_affect
        };
        FogSample {
            opacity: self.opacity_from(eye, dir, distance, start) * sky,
            color: self.inscattering(dir, to_sun),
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
