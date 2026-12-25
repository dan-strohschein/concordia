//! Decals in the reference (M21 21.18): each decal projects its material onto the surfaces it
//! overlaps as the renderer's forward pass does (`DecalProjector`, `DecalLayer`), lowest order
//! first. Normal and occlusion maps are not traced, as a surface's own are not.

use concordia_assets::TextureUv;
use concordia_core::math::Vec3;
use concordia_material::uv::UvPoint;
use concordia_material::{DecalLayer, MaterialProgram};
use concordia_render_types::{Decal, DecalProjector};

use crate::PathTraceError;
use crate::scene::{MaterialId, Scene, SceneBuilder};

/// A decal placed in the scene.
#[derive(Debug, Clone, PartialEq)]
pub struct SceneDecal {
    /// Where its box is and how it fades.
    pub projector: DecalProjector,
    /// The component (tint, albedo mix, emission energy, order).
    pub decal: Decal,
    /// Its decal material.
    pub material: u32,
}

impl SceneBuilder {
    /// Adds `decal` placed at `world` projecting `material` (a decal material); decals are kept
    /// lowest order first, ties in the order added.
    pub fn decal(
        &mut self,
        world: concordia_core::math::Mat4,
        decal: &Decal,
        material: MaterialId,
    ) -> Result<(), PathTraceError> {
        let fail = |m: String| Err(PathTraceError::Material(format!("decal: {m}")));
        let Some(m) = self.material_of(material) else {
            return fail(format!("material {} was not added", material.0));
        };
        if !m.source.is_decal() {
            return fail("its material is not a decal material (domain: Decal)".into());
        }
        decal.validate().or_else(fail)?;
        let Some(projector) = DecalProjector::new(world, decal) else {
            return fail("its box is degenerate (a zero scale)".into());
        };
        let at = self
            .decals
            .partition_point(|d| d.decal.sort_order <= decal.sort_order);
        self.decals.insert(
            at,
            SceneDecal {
                projector,
                decal: decal.clone(),
                material: material.0,
            },
        );
        Ok(())
    }
}

impl Scene {
    /// `program` (a surface's, textured at `at`) with every decal over `at` laid on it, in
    /// order; `None` when no decal reaches it.
    pub fn decaled(&self, program: &MaterialProgram, at: &UvPoint) -> Option<MaterialProgram> {
        let eye = self.camera.world.transform_point3(Vec3::ZERO);
        let n = at.world_normal.normalize_or_zero();
        let mut out: Option<MaterialProgram> = None;
        for d in &self.decals {
            let Some((layer, weight)) = self.decal_layer(d, at.world, n, eye) else {
                continue;
            };
            let under = out.as_ref().unwrap_or(program);
            out = Some(under.decaled(&layer, weight, d.decal.albedo_mix));
        }
        out
    }

    /// Decal `d`'s layer at world point `p` (unit normal `n`) and its fade, if it reaches `p`.
    pub fn decal_layer(
        &self,
        d: &SceneDecal,
        p: Vec3,
        n: Vec3,
        eye: Vec3,
    ) -> Option<(DecalLayer, f32)> {
        let local = d.projector.local(p)?;
        let fade = d.projector.fade(local, n, eye);
        if fade <= 0.0 {
            return None;
        }
        let uv = DecalProjector::uv(local).into();
        let point = UvPoint {
            uv0: uv,
            uv1: uv,
            world: p,
            world_normal: n,
            object: p,
            object_normal: n,
            color: concordia_core::math::Vec4::ONE,
        };
        let program = &self.materials.get(d.material as usize)?.program;
        let layer = DecalLayer::of(
            program,
            &|slot| self.slot_texel(slot, &point),
            d.decal.modulate,
            d.decal.emission_energy,
            &|tn| d.projector.normal(tn),
        )?;
        if !d.decal.filtered_edges {
            return Some((layer, fade));
        }
        let (_, slab) = program.slabs().first()?;
        let uv = DecalProjector::uv(local);
        let edge = |t: &Option<concordia_assets::AssetRef>, slot: &TextureUv| {
            self.edge_weight(t.as_ref(), slot, uv)
        };
        let base = edge(&slab.base_color_texture, &slab.base_color_uv);
        let emission = edge(&slab.emissive_texture, &slab.emissive_uv);
        Some((layer.bordered(base, emission), fade))
    }

    /// The edge weight (`DecalProjector::edge_weight`) of texture `t` read through `slot` at decal
    /// UV `uv`: 1 without one or read nearest.
    fn edge_weight(
        &self,
        t: Option<&concordia_assets::AssetRef>,
        slot: &TextureUv,
        uv: [f32; 2],
    ) -> f32 {
        let texture = t
            .filter(|_| !slot.nearest())
            .and_then(|t| self.texture_ids.get(t))
            .and_then(|&i| self.textures.get(i as usize));
        texture.map_or(1.0, |t| {
            DecalProjector::edge_weight(uv, [t.width, t.height])
        })
    }
}
