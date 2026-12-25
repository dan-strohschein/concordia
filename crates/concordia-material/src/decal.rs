//! Decals on a surface (M21 21.18, ADR-0441 7): what a decal material puts down at a point and how
//! it blends over the surface's factors. The CPU oracle of `decal.slang`, which the renderer's
//! forward pass and the GPU path tracer run.

use concordia_core::math::Vec3;

use crate::program::{MaterialProgram, TextureSlot};

/// The channels a decal writes besides base colour and emission (each where its texture is set,
/// as Godot's decal textures and Unreal's connected decal outputs).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DecalChannels {
    /// The normal map's normal.
    pub normal: bool,
    /// Roughness and metallic (the metallic-roughness texture).
    pub orm: bool,
    /// Occlusion (the occlusion texture).
    pub occlusion: bool,
}

/// A decal material at one point: its first slab with textures applied and the decal's tint.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DecalLayer {
    /// Linear base colour.
    pub base: Vec3,
    /// Opacity (the slab's alpha × the decal's).
    pub alpha: f32,
    /// Emitted luminance (strength, tint and energy applied).
    pub emissive: Vec3,
    /// Perceptual roughness.
    pub roughness: f32,
    /// Metalness.
    pub metallic: f32,
    /// Occlusion (1: none).
    pub occlusion: f32,
    /// The normal map's normal in world space.
    pub normal: Vec3,
    /// What it writes.
    pub channels: DecalChannels,
}

impl DecalLayer {
    /// The layer of decal material `program` where `texel` reads its slots (at the decal's UV),
    /// tinted by `tint` (RGB and opacity) with emission × `energy`; `to_world` turns a
    /// tangent-space normal into world space. `None` for a program without a slab.
    pub fn of(
        program: &MaterialProgram,
        texel: &dyn Fn(&TextureSlot) -> Option<[f32; 4]>,
        tint: [f32; 4],
        energy: f32,
        to_world: &dyn Fn(Vec3) -> Vec3,
    ) -> Option<Self> {
        let (_, authored) = program.slabs().first()?;
        let textured = program.textured_with(texel);
        let (_, s) = textured.slabs().first()?;
        let read = |t: &Option<concordia_assets::AssetRef>, uv| {
            t.as_ref().and_then(|texture| {
                texel(&TextureSlot {
                    texture,
                    uv,
                    triplanar: authored.triplanar,
                })
            })
        };
        let occlusion = read(&authored.occlusion_texture, authored.occlusion_uv)
            .map_or(1.0, |[r, ..]| 1.0 + (r - 1.0) * authored.occlusion_strength);
        let tn = read(&authored.normal_texture, authored.normal_uv).map_or(Vec3::Z, |t| {
            let n = Vec3::new(t[0], t[1], t[2]) * 2.0 - 1.0;
            Vec3::new(
                n.x * authored.normal_scale,
                n.y * authored.normal_scale,
                n.z,
            )
        });
        let rgb = Vec3::new(tint[0], tint[1], tint[2]);
        let [r, g, b, a] = s.base_color;
        Some(Self {
            base: Vec3::new(r, g, b) * rgb,
            alpha: a * tint[3],
            emissive: Vec3::from_array(s.emissive) * s.emissive_strength * rgb * energy,
            roughness: s.roughness,
            metallic: s.metallic,
            occlusion,
            normal: to_world(tn),
            channels: DecalChannels {
                normal: authored.normal_texture.is_some(),
                orm: authored.metallic_roughness_texture.is_some(),
                occlusion: authored.occlusion_texture.is_some(),
            },
        })
    }

    /// The layer read against a transparent border (`Decal::filtered_edges`, M21 21.123): base
    /// colour and opacity × `base`, emission × `emission` (their textures' edge weights).
    pub fn bordered(self, base: f32, emission: f32) -> Self {
        Self {
            base: self.base * base,
            alpha: self.alpha * base,
            emissive: self.emissive * emission,
            ..self
        }
    }

    /// The share of the surface it covers at `weight` (the fades): opacity × weight, in 0..=1.
    pub fn coverage(&self, weight: f32) -> f32 {
        (weight * self.alpha).clamp(0.0, 1.0)
    }

    /// Surface normal `n` (unit) under the layer at `weight`.
    pub fn normal_over(&self, n: Vec3, weight: f32) -> Vec3 {
        if !self.channels.normal {
            return n;
        }
        n.lerp(self.normal, self.coverage(weight)).normalize_or(n)
    }

    /// Surface occlusion `occlusion` under the layer at `weight` (multiplied in).
    pub fn occlusion_over(&self, occlusion: f32, weight: f32) -> f32 {
        match self.channels.occlusion {
            true => occlusion * (1.0 + (self.occlusion - 1.0) * self.coverage(weight)),
            false => occlusion,
        }
    }
}

impl MaterialProgram {
    /// The program with `layer` laid over every slab at `weight` (after [`Self::textured`]): base
    /// colour toward the layer's by `albedo_mix`, roughness and metallic when it writes them,
    /// emission added. Normals and occlusion are the caller's ([`DecalLayer::normal_over`]).
    pub fn decaled(&self, layer: &DecalLayer, weight: f32, albedo_mix: f32) -> Self {
        let w = layer.coverage(weight);
        let mix = (w * albedo_mix.clamp(0.0, 1.0)).clamp(0.0, 1.0);
        let mut out = self.clone();
        for slab in out.slabs_mut() {
            let base = Vec3::from_slice(&slab.base_color[..3]).lerp(layer.base, mix);
            slab.base_color[..3].copy_from_slice(&base.to_array());
            if layer.channels.orm {
                slab.roughness += (layer.roughness - slab.roughness) * w;
                slab.metallic += (layer.metallic - slab.metallic) * w;
            }
            let e = Vec3::from_array(slab.emissive) * slab.emissive_strength + layer.emissive * w;
            slab.emissive = e.to_array();
            slab.emissive_strength = 1.0;
        }
        out
    }
}
