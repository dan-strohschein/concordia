//! Translucent and coloured shadows (M10 10.3, ADR-0221): how casters are drawn by their alpha
//! mode, which lights get a transmittance layer beside their shadow map (only those whose range
//! holds a blended caster, Q3), and the cascades' layer textures.
//!
//! A layer holds, per shadow texel, the nearest blended caster's depth and the optical depth
//! (−log2 of the transmittance) of every blended caster over it, summed: summing is multiplying
//! front to back in log space, so no draw order changes it. A receiver behind the nearest blended
//! caster takes the layer's light. References: McGuire and Enderton, "Colored Stochastic Shadow
//! Maps" (I3D 2011); Unity HDRP's public documentation of transparent and coloured shadows.

use std::num::NonZeroU32;

use concordia_assets::{AlphaMode, AssetRef, Material};
use concordia_core::math::Vec4;
use concordia_rhi::{Device, Format, SampleCount, Texture, TextureDesc, TextureUsage};

use crate::RenderError;
use crate::kinds::Kinds;
use crate::pipelines::DEPTH;
use crate::skinning::Placement;
use crate::vsm::local::SlotLight;

/// The cascades' optical-depth targets (additively blended, per channel).
pub(crate) const OPTICAL: Format = Format::Rgba16Float;

/// How a shadow caster is drawn, by its material's alpha mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum CasterKind {
    /// Into the depth layer, whole.
    Opaque,
    /// Into the depth layer where its alpha reaches the cutoff (the cutout pipeline).
    Cutout,
    /// Into the transmittance layer only.
    Translucent,
}

impl CasterKind {
    /// The kind of a caster with alpha mode `mode`; `None` for additive and modulating surfaces,
    /// which cast nothing (they block no light).
    pub(crate) fn of(mode: AlphaMode) -> Option<Self> {
        match mode {
            AlphaMode::Opaque => Some(Self::Opaque),
            AlphaMode::Mask { .. } => Some(Self::Cutout),
            AlphaMode::Blend | AlphaMode::Premultiplied => Some(Self::Translucent),
            AlphaMode::Additive | AlphaMode::Modulate => None,
        }
    }

    /// The kind of a caster of `material`: as its alpha mode's, except that an opaque surface
    /// whose vertices a World Position Offset moves, or whose depth a Pixel Depth Offset pushes,
    /// casts through the cut-out passes, which run its material (and never cut it, being
    /// unmasked; M21 21.13, 21.71).
    pub(crate) fn of_material(material: &Material) -> Option<Self> {
        let runs_material = material.displacement().is_some() || material.offsets_depth();
        match Self::of(material.alpha_mode) {
            Some(Self::Opaque) if runs_material => Some(Self::Cutout),
            kind => kind,
        }
    }

    /// The pass running its material's mask or tint into virtual-shadow-map pages (`pages`) or a
    /// cascade (none: opaque, drawn whole).
    pub(crate) fn mask_pass(self, pages: bool) -> Option<crate::pipelines::MaskPass> {
        use crate::pipelines::MaskPass;
        match (self, pages) {
            (Self::Opaque, _) => None,
            (Self::Cutout, false) => Some(MaskPass::Cutout),
            (Self::Cutout, true) => Some(MaskPass::PageCutout),
            (Self::Translucent, false) => Some(MaskPass::Optical),
            (Self::Translucent, true) => Some(MaskPass::PageTranslucent),
        }
    }
}

/// Which lights get a transmittance layer this frame.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct LayerPlan {
    /// The sun (it casts and some blended caster casts).
    pub(crate) sun: bool,
    /// Each local slot (its light's range reaches a blended caster's sphere).
    pub(crate) locals: Vec<bool>,
}

impl LayerPlan {
    /// Plans the layers: `sun` when the sun casts, `blended` the blended casters' world spheres
    /// (centre, radius), `slots` the shadowed local lights' slots.
    pub(crate) fn new(sun: bool, blended: &[Vec4], slots: &[Option<SlotLight>]) -> Self {
        let reaches = |l: &SlotLight| {
            blended
                .iter()
                .any(|s| l.position.distance(s.truncate()) <= l.range + s.w)
        };
        Self {
            sun: sun && !blended.is_empty(),
            locals: slots
                .iter()
                .map(|slot| slot.as_ref().is_some_and(reaches))
                .collect(),
        }
    }

    /// Layers allocated (lights with one).
    pub(crate) fn count(&self) -> u64 {
        u64::from(self.sun) + self.locals.iter().filter(|l| **l).count() as u64
    }
}

/// The world spheres of every blended draw that casts shadows (`spheres` gives each draw's).
pub(crate) fn blended_spheres(
    kinds: &Kinds,
    materials: &std::collections::BTreeMap<AssetRef, Material>,
    placements: &[Placement],
) -> Vec<Vec4> {
    let blended = kinds.each(|k| {
        let material = materials.get(&k.material).filter(|_| k.cast_shadows);
        material.is_some_and(|m| CasterKind::of(m.alpha_mode) == Some(CasterKind::Translucent))
    });
    if !blended.answers().contains(&true) {
        return Vec::new();
    }
    let placed = placements.iter().enumerate();
    placed
        .filter(|(item, _)| blended[*item])
        .map(|(_, p)| crate::vsm::world_sphere(p.bounds, &p.world))
        .collect()
}

/// One cascade's layer: its nearest translucent depth and its optical depth, each with its
/// bindless index.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct CascadeLayer {
    pub(crate) depth: (Texture, u32),
    pub(crate) optical: (Texture, u32),
}

/// The cascades' layers, kept across frames while the sun has one (re-made when the size or count
/// changes, freed when it has none).
#[derive(Default)]
pub(crate) struct CascadeLayers {
    resolution: u32,
    layers: Vec<CascadeLayer>,
}

impl CascadeLayers {
    /// Layers for `count` cascades at `resolution` (`count` 0 frees them).
    pub(crate) fn ensure(
        &mut self,
        device: &dyn Device,
        resolution: u32,
        count: usize,
    ) -> Result<&[CascadeLayer], RenderError> {
        if self.resolution == resolution && self.layers.len() == count {
            return Ok(&self.layers);
        }
        self.destroy(device);
        let side = NonZeroU32::new(resolution).ok_or_else(|| {
            RenderError::InvalidSettings("shadow layer resolution must be positive".into())
        })?;
        for i in 0..count {
            let texture = |format, label: String| -> Result<(Texture, u32), RenderError> {
                let t = device.create_texture(&TextureDesc {
                    width: side,
                    height: side,
                    mip_levels: NonZeroU32::MIN,
                    samples: SampleCount::X1,
                    format,
                    usage: TextureUsage::RENDER_TARGET
                        | TextureUsage::SAMPLED
                        | TextureUsage::BINDLESS,
                    label,
                    ..Default::default()
                })?;
                Ok((t, device.texture_index(t)?.0))
            };
            self.layers.push(CascadeLayer {
                depth: texture(DEPTH, format!("shadow layer depth {i}"))?,
                optical: texture(OPTICAL, format!("shadow layer {i}"))?,
            });
        }
        self.resolution = resolution;
        Ok(&self.layers)
    }

    /// Frees the textures.
    pub(crate) fn destroy(&mut self, device: &dyn Device) {
        for l in self.layers.drain(..) {
            device.destroy_texture(l.depth.0);
            device.destroy_texture(l.optical.0);
        }
        self.resolution = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use concordia_core::math::Vec3;

    fn spot(at: Vec3, range: f32) -> Option<SlotLight> {
        Some(SlotLight {
            position: at,
            direction: Vec3::NEG_Y,
            range,
            spot: Some(0.5),
            settings: Default::default(),
            source_radius: 0.0,
        })
    }

    /// An opaque surface a World Position Offset moves casts through the cut-out passes (they run
    /// its material); other modes keep their kinds (M21 21.13).
    #[test]
    fn displaced_opaque_casters_run_their_material() {
        let mut m = concordia_assets::read_material(
            r#"(
            nodes: { "surface": Slab(()) },
            root: "surface",
            shader: (
                nodes: { "up": (op: "const.vec3", inputs: {"value": Value(Vec3((0.0, 0.2, 0.0)))}) },
                drives: { "vertex.world_position_offset": Link("up", "out") },
            ),
        )"#,
        )
        .unwrap();
        assert_eq!(CasterKind::of_material(&m), Some(CasterKind::Cutout));
        m.alpha_mode = AlphaMode::Blend;
        assert_eq!(CasterKind::of_material(&m), Some(CasterKind::Translucent));
        m.alpha_mode = AlphaMode::Additive;
        assert_eq!(CasterKind::of_material(&m), None);
        assert_eq!(
            CasterKind::of_material(&Material::default()),
            Some(CasterKind::Opaque)
        );
    }

    #[test]
    fn kinds_follow_the_alpha_mode() {
        assert_eq!(CasterKind::of(AlphaMode::Opaque), Some(CasterKind::Opaque));
        assert_eq!(
            CasterKind::of(AlphaMode::Mask { cutoff: 0.5 }),
            Some(CasterKind::Cutout)
        );
        assert_eq!(
            CasterKind::of(AlphaMode::Blend),
            Some(CasterKind::Translucent)
        );
        assert_eq!(
            CasterKind::of(AlphaMode::Premultiplied),
            Some(CasterKind::Translucent)
        );
        assert_eq!(
            CasterKind::of(AlphaMode::Additive),
            None,
            "additive casts nothing"
        );
    }

    #[test]
    fn no_blended_caster_no_layer() {
        let plan = LayerPlan::new(true, &[], &[spot(Vec3::ZERO, 10.0), None]);
        assert_eq!(plan.count(), 0);
        assert_eq!(plan.locals, vec![false, false]);
    }

    #[test]
    fn only_lights_reaching_a_blended_caster_get_one() {
        let glass = [Vec3::new(3.0, 0.0, 0.0).extend(0.5)];
        let slots = [
            spot(Vec3::ZERO, 2.6), // reaches the sphere's edge
            spot(Vec3::ZERO, 2.4), // falls short
            None,
            spot(Vec3::new(3.0, 1.0, 0.0), 1.0),
        ];
        let plan = LayerPlan::new(true, &glass, &slots);
        assert_eq!(plan.locals, vec![true, false, false, true]);
        assert!(plan.sun);
        assert_eq!(plan.count(), 3);
        let no_sun = LayerPlan::new(false, &glass, &slots);
        assert!(!no_sun.sun);
        assert_eq!(no_sun.count(), 2);
    }
}
