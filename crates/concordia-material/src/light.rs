//! Custom lighting (M21 21.16, ADR-0441 6): a custom-lit slab's response to one light, the CPU
//! oracle of `material.slang`'s `custom_light` (line for line). Per light it is
//! `diffuse × base × (1 − metallic) + specular + rim`, with the light's colour and attenuation
//! inside each term, as Godot's `light()` accumulates `DIFFUSE_LIGHT` and `SPECULAR_LIGHT`.

use std::f32::consts::PI;

/// Burley's grazing-retro-reflection F90 = 0.5 + `BURLEY_RETRO` × roughness × (L·H)², the
/// paper's own, which Godot 4.6.3's `diffuse_burley` matches within 0.3% (M21 21.119, ADR-0545).
pub const BURLEY_RETRO: f32 = 2.0;

use concordia_assets::{AssetRef, LightDiffuse, LightModel, LightSpecular, Slab};
use concordia_core::math::Vec3;
use concordia_material_graph::ShaderLight;

use crate::bsdf::{f0, rgb, specular_lobe, standard_diffuse};

/// One light at a shading point.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LightSample {
    /// Direction toward the light (any length).
    pub direction: Vec3,
    /// Colour × intensity reaching a surface facing it, before attenuation (what a BSDF's
    /// result is multiplied by).
    pub color: Vec3,
    /// Distance (the inverse square included, so it may pass 1), cone and shadow attenuation.
    pub attenuation: f32,
    /// A directional light (the sun).
    pub directional: bool,
}

/// What a custom-lit slab reads beyond its factors: its ramp texture and the material's light
/// function.
pub trait LightInputs {
    /// Ramp `texture`'s linear RGB at `u` (v = 0.5).
    fn ramp(&self, texture: &AssetRef, u: f32) -> Vec3;
    /// The light function's `light.diffuse` and `light.specular` for `light` (zero undriven).
    fn function(&self, light: &ShaderLight) -> [Vec3; 2];
}

/// No ramp texture (white) and no light function (zero).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NoLightInputs;

impl LightInputs for NoLightInputs {
    fn ramp(&self, _: &AssetRef, _: f32) -> Vec3 {
        Vec3::ONE
    }

    fn function(&self, _: &ShaderLight) -> [Vec3; 2] {
        [Vec3::ZERO; 2]
    }
}

/// `slab`'s response to `light` under `model` around normal `n`, seen along `v` (zero for zero
/// or non-finite directions).
pub fn custom_light(
    slab: &Slab,
    model: &LightModel,
    (n, v): (Vec3, Vec3),
    light: &LightSample,
    inputs: &dyn LightInputs,
) -> Vec3 {
    let (n, v, l) = (
        n.normalize_or_zero(),
        v.normalize_or_zero(),
        light.direction.normalize_or_zero(),
    );
    if n == Vec3::ZERO || v == Vec3::ZERO || l == Vec3::ZERO {
        return Vec3::ZERO;
    }
    let atten = light.attenuation.max(0.0);
    let c = light.color;
    let nl = n.dot(l);
    let x = nl.max(0.0) * atten;
    let function = || inputs.function(&shader_light(slab, n, l, light));
    let diffuse = match &model.diffuse {
        LightDiffuse::Lambert => c * x / PI,
        LightDiffuse::Wrap { wrap } => c * (((nl + wrap) / (1.0 + wrap)).max(0.0) * atten) / PI,
        LightDiffuse::Toon { bands, smoothness } => c * toon_bands(x, *bands, *smoothness) / PI,
        LightDiffuse::Ramp { texture } => c * inputs.ramp(texture, x) / PI,
        LightDiffuse::Function => function()[0],
        LightDiffuse::Burley => c * (x * burley(slab.roughness, n, v, l)) / PI,
        LightDiffuse::None | LightDiffuse::Standard => Vec3::ZERO,
    };
    // The slab's own diffuse (M21 21.100), already holding its albedo and energy share.
    let standard = match model.diffuse {
        LightDiffuse::Standard => standard_diffuse(slab, n.dot(v).abs() + 1e-5) * c * x,
        _ => Vec3::ZERO,
    };
    let specular = match &model.specular {
        LightSpecular::Ggx => specular_lobe(slab, n, v, l) * c * atten,
        LightSpecular::Toon { size, smoothness } => {
            let h = (v + l).normalize_or_zero();
            let lit = f32::from(u8::from(nl > 0.0 && h != Vec3::ZERO));
            f0(slab) * toon_highlight(n.dot(h), *size, *smoothness) * lit * c * atten
        }
        LightSpecular::Function => function()[1],
        LightSpecular::None => Vec3::ZERO,
    };
    // Lit side only, not scaled by N·L (M21 21.103: Godot's rim is the same lit from the front
    // or 45° aside); power 0 is flat (M21 21.119, Godot's rim at roughness 1).
    let rim = model.rim.filter(|_| nl > 0.0).map_or(Vec3::ZERO, |r| {
        let edge = match r.power > 0.0 {
            true => (1.0 - n.dot(v).clamp(0.0, 1.0)).powf(r.power),
            false => 1.0,
        };
        let tint = Vec3::ONE.lerp(rgb(slab), r.tint);
        tint * c * (r.strength * edge * atten / PI)
    });
    diffuse * rgb(slab) * (1.0 - slab.metallic) + standard + specular + rim
}

/// Burley's diffuse factor at `roughness` for unit `n`, `v` and `l` (1 for Lambert): both Schlick
/// weights pulled toward F90 ([`BURLEY_RETRO`]).
pub fn burley(roughness: f32, n: Vec3, v: Vec3, l: Vec3) -> f32 {
    let h = (v + l).normalize_or_zero();
    let lh = l.dot(h).clamp(0.0, 1.0);
    let f90 = 0.5 + BURLEY_RETRO * roughness.clamp(0.0, 1.0) * lh * lh;
    let weight = |cos: f32| 1.0 + (f90 - 1.0) * (1.0 - cos.clamp(0.0, 1.0)).powi(5);
    weight(n.dot(l)) * weight(n.dot(v).abs() + 1e-5)
}

/// The light function's inputs for `slab` lit by `light` (unit `n` and `l`).
fn shader_light(slab: &Slab, n: Vec3, l: Vec3, light: &LightSample) -> ShaderLight {
    ShaderLight {
        direction: l.to_array(),
        color: light.color.to_array(),
        attenuation: light.attenuation.max(0.0),
        directional: f32::from(u8::from(light.directional)),
        normal: n.to_array(),
        albedo: rgb(slab).to_array(),
        roughness: slab.roughness,
        metallic: slab.metallic,
        specular: slab.specular,
    }
}

/// `x` (0..1) in `bands` cel steps, each step's edge softened over `smoothness` of a band; 0
/// where `x` is.
pub fn toon_bands(x: f32, bands: u32, smoothness: f32) -> f32 {
    if x.is_nan() || x <= 0.0 {
        return 0.0;
    }
    let b = bands.max(1) as f32;
    let q = x.min(1.0) * b;
    let step = q.floor() + smooth(0.0, smoothness.max(0.0), q - q.floor());
    step.min(b) / b
}

/// A hard highlight: 1 where `noh` passes 1 − `size`, its edge softened by `smoothness`.
pub fn toon_highlight(noh: f32, size: f32, smoothness: f32) -> f32 {
    let edge = 1.0 - size;
    let w = 0.5 * smoothness * size;
    smooth(edge - w, edge + w, noh)
}

/// Hermite smoothstep that is a step at `x >= lo` when `hi == lo` (`ls_smooth`).
fn smooth(lo: f32, hi: f32, x: f32) -> f32 {
    if hi == lo {
        return f32::from(u8::from(x >= lo));
    }
    let t = ((x - lo) / (hi - lo)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
