//! Godot's `FastNoiseLite` for gameplay (M21 21.29). Unreal has only `FMath::PerlinNoise*`, so
//! level generation follows Godot: the same algorithm (Auburn's MIT FastNoise Lite, through its
//! official Rust port, single precision as Godot's `real_t`), the same defaults, and Godot's
//! wrapper order (offset first, then the domain warp; `get_noise_1d` samples y = 0 and applies
//! the offset and warp twice, as Godot does). Pure math on `+ − × ÷`, `floor` and `sqrt`, so
//! native and WASM builds agree bit for bit; no host call.
//!
//! [`NoiseSettings`] is the resource's properties (keep it in a component: modules keep no
//! state between runs); [`FastNoiseLite`] is a sampler built from it.

use concordia_reflect::Reflect;
use fastnoise_lite as fnl;
use serde::{Deserialize, Serialize};

use crate::image::{Image, ImageError, ImageFormat};

/// Godot's `FastNoiseLite.NoiseType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "script.NoiseType")]
pub enum NoiseType {
    /// `TYPE_SIMPLEX` (OpenSimplex2).
    Simplex,
    /// `TYPE_SIMPLEX_SMOOTH` (OpenSimplex2S), Godot's default.
    #[default]
    SimplexSmooth,
    /// `TYPE_CELLULAR` (Worley).
    Cellular,
    /// `TYPE_PERLIN`.
    Perlin,
    /// `TYPE_VALUE_CUBIC`.
    ValueCubic,
    /// `TYPE_VALUE`.
    Value,
}

/// Godot's `FastNoiseLite.FractalType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "script.FractalType")]
pub enum FractalType {
    /// `FRACTAL_NONE`.
    None,
    /// `FRACTAL_FBM`, Godot's default.
    #[default]
    Fbm,
    /// `FRACTAL_RIDGED`.
    Ridged,
    /// `FRACTAL_PING_PONG`.
    PingPong,
}

/// Godot's `FastNoiseLite.CellularDistanceFunction`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "script.CellularDistance")]
pub enum CellularDistance {
    /// `DISTANCE_EUCLIDEAN`, Godot's default.
    #[default]
    Euclidean,
    /// `DISTANCE_EUCLIDEAN_SQUARED`.
    EuclideanSquared,
    /// `DISTANCE_MANHATTAN`.
    Manhattan,
    /// `DISTANCE_HYBRID`.
    Hybrid,
}

/// Godot's `FastNoiseLite.CellularReturnType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "script.CellularReturn")]
pub enum CellularReturn {
    /// `RETURN_CELL_VALUE`.
    CellValue,
    /// `RETURN_DISTANCE`, Godot's default.
    #[default]
    Distance,
    /// `RETURN_DISTANCE2`.
    Distance2,
    /// `RETURN_DISTANCE2_ADD`.
    Distance2Add,
    /// `RETURN_DISTANCE2_SUB`.
    Distance2Sub,
    /// `RETURN_DISTANCE2_MUL`.
    Distance2Mul,
    /// `RETURN_DISTANCE2_DIV`.
    Distance2Div,
}

/// Godot's `FastNoiseLite.DomainWarpType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "script.DomainWarpType")]
pub enum DomainWarpType {
    /// `DOMAIN_WARP_SIMPLEX`, Godot's default.
    #[default]
    Simplex,
    /// `DOMAIN_WARP_SIMPLEX_REDUCED`.
    SimplexReduced,
    /// `DOMAIN_WARP_BASIC_GRID`.
    BasicGrid,
}

/// Godot's `FastNoiseLite.DomainWarpFractalType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "script.DomainWarpFractal")]
pub enum DomainWarpFractal {
    /// `DOMAIN_WARP_FRACTAL_NONE`.
    None,
    /// `DOMAIN_WARP_FRACTAL_PROGRESSIVE`, Godot's default.
    #[default]
    Progressive,
    /// `DOMAIN_WARP_FRACTAL_INDEPENDENT`.
    Independent,
}

/// A `FastNoiseLite` resource's properties, with Godot's names and defaults.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "script.NoiseSettings", default)]
pub struct NoiseSettings {
    /// `noise_type`.
    pub noise_type: NoiseType,
    /// `seed` (also the warp's).
    pub seed: i32,
    /// `frequency`.
    pub frequency: f32,
    /// `offset`, added to every sample position.
    pub offset: [f32; 3],
    /// `fractal_type`.
    pub fractal_type: FractalType,
    /// `fractal_octaves`.
    pub fractal_octaves: i32,
    /// `fractal_lacunarity`.
    pub fractal_lacunarity: f32,
    /// `fractal_gain`.
    pub fractal_gain: f32,
    /// `fractal_weighted_strength`.
    pub fractal_weighted_strength: f32,
    /// `fractal_ping_pong_strength`.
    pub fractal_ping_pong_strength: f32,
    /// `cellular_distance_function`.
    pub cellular_distance_function: CellularDistance,
    /// `cellular_return_type`.
    pub cellular_return_type: CellularReturn,
    /// `cellular_jitter`.
    pub cellular_jitter: f32,
    /// `domain_warp_enabled`.
    pub domain_warp_enabled: bool,
    /// `domain_warp_type`.
    pub domain_warp_type: DomainWarpType,
    /// `domain_warp_amplitude`.
    pub domain_warp_amplitude: f32,
    /// `domain_warp_frequency`.
    pub domain_warp_frequency: f32,
    /// `domain_warp_fractal_type`.
    pub domain_warp_fractal_type: DomainWarpFractal,
    /// `domain_warp_fractal_octaves`.
    pub domain_warp_fractal_octaves: i32,
    /// `domain_warp_fractal_lacunarity`.
    pub domain_warp_fractal_lacunarity: f32,
    /// `domain_warp_fractal_gain`.
    pub domain_warp_fractal_gain: f32,
}

impl Default for NoiseSettings {
    fn default() -> Self {
        Self {
            noise_type: NoiseType::SimplexSmooth,
            seed: 0,
            frequency: 0.01,
            offset: [0.0; 3],
            fractal_type: FractalType::Fbm,
            fractal_octaves: 5,
            fractal_lacunarity: 2.0,
            fractal_gain: 0.5,
            fractal_weighted_strength: 0.0,
            fractal_ping_pong_strength: 2.0,
            cellular_distance_function: CellularDistance::Euclidean,
            cellular_return_type: CellularReturn::Distance,
            cellular_jitter: 1.0,
            domain_warp_enabled: false,
            domain_warp_type: DomainWarpType::Simplex,
            domain_warp_amplitude: 30.0,
            domain_warp_frequency: 0.05,
            domain_warp_fractal_type: DomainWarpFractal::Progressive,
            domain_warp_fractal_octaves: 5,
            domain_warp_fractal_lacunarity: 6.0,
            domain_warp_fractal_gain: 0.5,
        }
    }
}

/// A noise sampler (Godot's `FastNoiseLite`): settings plus the generator and warp they build.
pub struct FastNoiseLite {
    settings: NoiseSettings,
    noise: fnl::FastNoiseLite,
    warp: fnl::FastNoiseLite,
}

impl std::fmt::Debug for FastNoiseLite {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("FastNoiseLite")
            .field(&self.settings)
            .finish()
    }
}

impl Clone for FastNoiseLite {
    fn clone(&self) -> Self {
        Self::new(self.settings.clone())
    }
}

impl Default for FastNoiseLite {
    fn default() -> Self {
        Self::new(NoiseSettings::default())
    }
}

impl From<NoiseSettings> for FastNoiseLite {
    fn from(settings: NoiseSettings) -> Self {
        Self::new(settings)
    }
}

impl FastNoiseLite {
    /// A sampler for `settings` (any values: Godot accepts every one, and none panics).
    pub fn new(settings: NoiseSettings) -> Self {
        Self {
            noise: generator(&settings),
            warp: warp(&settings),
            settings,
        }
    }

    /// Its settings.
    pub fn settings(&self) -> &NoiseSettings {
        &self.settings
    }

    /// Changes its settings (Godot's property setters).
    pub fn set_settings(&mut self, settings: NoiseSettings) {
        *self = Self::new(settings);
    }

    /// Noise at `x` in about [-1, 1] (Godot's `get_noise_1d`: y = 0).
    pub fn get_noise_1d(&self, x: f32) -> f32 {
        let mut x = x + self.settings.offset[0];
        if self.settings.domain_warp_enabled {
            x = self.warp.domain_warp_2d(x, 0.0).0;
        }
        self.get_noise_2d(x, 0.0)
    }

    /// Noise at (x, y) in about [-1, 1] (Godot's `get_noise_2d`).
    pub fn get_noise_2d(&self, x: f32, y: f32) -> f32 {
        let (mut x, mut y) = (x + self.settings.offset[0], y + self.settings.offset[1]);
        if self.settings.domain_warp_enabled {
            (x, y) = self.warp.domain_warp_2d(x, y);
        }
        self.noise.get_noise_2d(x, y)
    }

    /// Noise at (x, y, z) in about [-1, 1] (Godot's `get_noise_3d`).
    pub fn get_noise_3d(&self, x: f32, y: f32, z: f32) -> f32 {
        let [ox, oy, oz] = self.settings.offset;
        let (mut x, mut y, mut z) = (x + ox, y + oy, z + oz);
        if self.settings.domain_warp_enabled {
            (x, y, z) = self.warp.domain_warp_3d(x, y, z);
        }
        self.noise.get_noise_3d(x, y, z)
    }

    /// The noise over a width × height grid as an L8 image (Godot's `Noise.get_image`; Godot's
    /// defaults are `invert` false, `in_3d_space` false, `normalize` true). Normalized maps
    /// the grid's own minimum to 0 and maximum to 255; otherwise [-1, 1] maps to [0, 255].
    pub fn get_image(
        &self,
        width: u32,
        height: u32,
        invert: bool,
        in_3d_space: bool,
        normalize: bool,
    ) -> Result<Image, ImageError> {
        crate::image::byte_len(width, height, ImageFormat::L8)?;
        let values: Vec<f32> = (0..height)
            .flat_map(|y| (0..width).map(move |x| (x as f32, y as f32)))
            .map(|(x, y)| match in_3d_space {
                true => self.get_noise_3d(x, y, 0.0),
                false => self.get_noise_2d(x, y),
            })
            .collect();
        let bytes = levels(&values, normalize)
            .into_iter()
            .map(|l| if invert { 255 - l } else { l })
            .collect();
        Image::from_data(width, height, ImageFormat::L8, bytes)
    }
}

impl FastNoiseLite {
    /// The noise over a width × height × depth grid as one L8 image per depth slice (Godot's
    /// `Noise.get_image_3d`; M21 21.59, what a `NoiseTexture3D` holds). Normalized maps the
    /// whole volume's minimum to 0 and maximum to 255.
    pub fn get_image_3d(
        &self,
        size: [u32; 3],
        invert: bool,
        normalize: bool,
    ) -> Result<Vec<Image>, ImageError> {
        self.images_3d(size, None, invert, normalize)
    }

    /// [`get_image_3d`](Self::get_image_3d) tiling in every axis (Godot's documented default
    /// `Noise.get_seamless_image_3d`): the noise is sampled `skirt` of the size (0.1 in Godot)
    /// longer on each axis, its halves swap places so the old edges meet in the middle, and the
    /// extra strip is blended over that seam along a smootherstep.
    pub fn get_seamless_image_3d(
        &self,
        size: [u32; 3],
        invert: bool,
        skirt: f32,
        normalize: bool,
    ) -> Result<Vec<Image>, ImageError> {
        self.images_3d(size, Some(skirt), invert, normalize)
    }

    /// [`get_image`](Self::get_image) tiling in both axes (Godot's `Noise.get_seamless_image`),
    /// made seamless as [`get_seamless_image_3d`](Self::get_seamless_image_3d) is.
    pub fn get_seamless_image(
        &self,
        [width, height]: [u32; 2],
        invert: bool,
        in_3d_space: bool,
        skirt: f32,
        normalize: bool,
    ) -> Result<Image, ImageError> {
        crate::image::byte_len(width, height, ImageFormat::L8)?;
        let sample = |p: [f32; 3]| match in_3d_space {
            true => self.get_noise_3d(p[0], p[1], 0.0),
            false => self.get_noise_2d(p[0], p[1]),
        };
        let values = grid([width, height, 1], Some(skirt), &sample);
        let bytes = inverted(levels(&values, normalize), invert);
        Image::from_data(width, height, ImageFormat::L8, bytes)
    }

    fn images_3d(
        &self,
        [w, h, d]: [u32; 3],
        skirt: Option<f32>,
        invert: bool,
        normalize: bool,
    ) -> Result<Vec<Image>, ImageError> {
        crate::image::byte_len(w, h, ImageFormat::L8)?;
        let slice = w as usize * h as usize;
        let values = grid([w, h, d], skirt, &|p| self.get_noise_3d(p[0], p[1], p[2]));
        let bytes = inverted(levels(&values, normalize), invert);
        bytes
            .chunks(slice.max(1))
            .map(|b| Image::from_data(w, h, ImageFormat::L8, b.to_vec()))
            .collect()
    }
}

/// `sample` over a w × h × d grid (x fastest), made to tile when `skirt` is given.
fn grid(size: [u32; 3], skirt: Option<f32>, sample: &dyn Fn([f32; 3]) -> f32) -> Vec<f32> {
    let Some(skirt) = skirt else {
        return sampled(size, sample);
    };
    let strips = size.map(|n| strip(n, skirt));
    let mut dims: [usize; 3] = std::array::from_fn(|a| (size[a] + strips[a]) as usize);
    let mut values = sampled(dims.map(|d| d as u32), sample);
    for axis in 0..3 {
        values = fold(
            &values,
            &mut dims,
            axis,
            size[axis] as usize,
            strips[axis] as usize,
        );
    }
    values
}

/// `sample` at every texel of a grid (x fastest).
fn sampled([w, h, d]: [u32; 3], sample: &dyn Fn([f32; 3]) -> f32) -> Vec<f32> {
    let mut out = Vec::with_capacity(w as usize * h as usize * d as usize);
    for z in 0..d {
        for y in 0..h {
            for x in 0..w {
                out.push(sample([x, y, z].map(|v| v as f32)));
            }
        }
    }
    out
}

/// The extra texels sampled past an axis of `n` for its seam: `skirt` of it (at most half, at
/// least one), none for an axis of one texel.
fn strip(n: u32, skirt: f32) -> u32 {
    match n > 1 {
        true => ((skirt.clamp(0.0, 0.5) * n as f32) as u32).clamp(1, n / 2),
        false => 0,
    }
}

/// Godot's documented default `Noise.get_seamless_image` along one axis: of an image sampled
/// `extra` texels longer than `n`, the two halves of the first `n` swap places, so the old edges
/// meet in the middle and the new edges are neighbours in the noise (it tiles); the extra strip,
/// which continues the noise past the old far edge, is blended over the texels after that seam,
/// whole at the seam and fading to none at the strip's end along a smootherstep (fitted to
/// Godot's own images within one grey level, M21 21.104).
fn fold(values: &[f32], dims: &mut [usize; 3], axis: usize, n: usize, extra: usize) -> Vec<f32> {
    let stride: usize = dims[..axis].iter().product();
    let outer: usize = dims[axis + 1..].iter().product();
    let long = dims[axis];
    debug_assert_eq!(long, n + extra);
    let half = n / 2;
    let mut out = Vec::with_capacity(stride * n * outer);
    for o in 0..outer {
        for i in 0..n {
            let j = (i + half) % n;
            for s in 0..stride {
                let at = |k: usize| values[(o * long + k) * stride + s];
                let here = at(j);
                out.push(match j < extra {
                    true => {
                        let strip = 1.0 - smootherstep(j as f32 / extra as f32);
                        here + (at(n + j) - here) * strip
                    }
                    false => here,
                });
            }
        }
    }
    dims[axis] = n;
    out
}

/// Perlin's smootherstep, 6t⁵ − 15t⁴ + 10t³, of `t` in 0..=1.
fn smootherstep(t: f32) -> f32 {
    debug_assert!((0.0..=1.0).contains(&t));
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

fn inverted(levels: Vec<u8>, invert: bool) -> Vec<u8> {
    match invert {
        true => levels.into_iter().map(|l| 255 - l).collect(),
        false => levels,
    }
}

/// Godot's `Noise::_get_image` byte levels (truncated, as its `static_cast<uint8_t>`).
fn levels(values: &[f32], normalize: bool) -> Vec<u8> {
    if !normalize {
        return values
            .iter()
            .map(|v| (v * 127.5 + 127.5).clamp(0.0, 255.0) as u8)
            .collect();
    }
    let (min, max) = values.iter().fold((f32::MAX, -f32::MAX), |(lo, hi), v| {
        (lo.min(*v), hi.max(*v))
    });
    values
        .iter()
        .map(|v| match max == min {
            true => 0,
            false => ((v - min) / (max - min) * 255.0).clamp(0.0, 255.0) as u8,
        })
        .collect()
}

/// The generator `settings` describe (Godot's `_noise`).
fn generator(s: &NoiseSettings) -> fnl::FastNoiseLite {
    let mut n = fnl::FastNoiseLite::new();
    n.set_noise_type(Some(match s.noise_type {
        NoiseType::Simplex => fnl::NoiseType::OpenSimplex2,
        NoiseType::SimplexSmooth => fnl::NoiseType::OpenSimplex2S,
        NoiseType::Cellular => fnl::NoiseType::Cellular,
        NoiseType::Perlin => fnl::NoiseType::Perlin,
        NoiseType::ValueCubic => fnl::NoiseType::ValueCubic,
        NoiseType::Value => fnl::NoiseType::Value,
    }));
    n.set_seed(Some(s.seed));
    n.set_frequency(Some(s.frequency));
    n.set_fractal_type(Some(match s.fractal_type {
        FractalType::None => fnl::FractalType::None,
        FractalType::Fbm => fnl::FractalType::FBm,
        FractalType::Ridged => fnl::FractalType::Ridged,
        FractalType::PingPong => fnl::FractalType::PingPong,
    }));
    n.set_fractal_octaves(Some(s.fractal_octaves));
    n.set_fractal_lacunarity(Some(s.fractal_lacunarity));
    n.set_fractal_gain(Some(s.fractal_gain));
    n.set_fractal_weighted_strength(Some(s.fractal_weighted_strength));
    n.set_fractal_ping_pong_strength(Some(s.fractal_ping_pong_strength));
    n.set_cellular_distance_function(Some(match s.cellular_distance_function {
        CellularDistance::Euclidean => fnl::CellularDistanceFunction::Euclidean,
        CellularDistance::EuclideanSquared => fnl::CellularDistanceFunction::EuclideanSq,
        CellularDistance::Manhattan => fnl::CellularDistanceFunction::Manhattan,
        CellularDistance::Hybrid => fnl::CellularDistanceFunction::Hybrid,
    }));
    n.set_cellular_return_type(Some(match s.cellular_return_type {
        CellularReturn::CellValue => fnl::CellularReturnType::CellValue,
        CellularReturn::Distance => fnl::CellularReturnType::Distance,
        CellularReturn::Distance2 => fnl::CellularReturnType::Distance2,
        CellularReturn::Distance2Add => fnl::CellularReturnType::Distance2Add,
        CellularReturn::Distance2Sub => fnl::CellularReturnType::Distance2Sub,
        CellularReturn::Distance2Mul => fnl::CellularReturnType::Distance2Mul,
        CellularReturn::Distance2Div => fnl::CellularReturnType::Distance2Div,
    }));
    n.set_cellular_jitter(Some(s.cellular_jitter));
    n
}

/// The domain warp `settings` describe (Godot's `_domain_warp_noise`).
fn warp(s: &NoiseSettings) -> fnl::FastNoiseLite {
    let mut w = fnl::FastNoiseLite::new();
    w.set_domain_warp_type(Some(match s.domain_warp_type {
        DomainWarpType::Simplex => fnl::DomainWarpType::OpenSimplex2,
        DomainWarpType::SimplexReduced => fnl::DomainWarpType::OpenSimplex2Reduced,
        DomainWarpType::BasicGrid => fnl::DomainWarpType::BasicGrid,
    }));
    w.set_seed(Some(s.seed));
    w.set_domain_warp_amp(Some(s.domain_warp_amplitude));
    w.set_frequency(Some(s.domain_warp_frequency));
    w.set_fractal_type(Some(match s.domain_warp_fractal_type {
        DomainWarpFractal::None => fnl::FractalType::None,
        DomainWarpFractal::Progressive => fnl::FractalType::DomainWarpProgressive,
        DomainWarpFractal::Independent => fnl::FractalType::DomainWarpIndependent,
    }));
    w.set_fractal_octaves(Some(s.domain_warp_fractal_octaves));
    w.set_fractal_lacunarity(Some(s.domain_warp_fractal_lacunarity));
    w.set_fractal_gain(Some(s.domain_warp_fractal_gain));
    w
}
