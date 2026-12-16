//! A material's fixed-function forward state (M21 21.12): the part of a forward pipeline's key
//! that materials choose, mapped from the material's blend mode, cull and depth settings.

use concordia_assets::{AlphaMode, FaceCull, Material};
use concordia_rhi::{BlendMode, CullMode};

/// Culling, blending and depth for one material's forward draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct SurfaceState {
    /// Faces culled.
    pub(crate) cull: CullMode,
    /// How its colour meets what is behind.
    pub(crate) blend: BlendMode,
    /// Depth tested (else drawn over what is there).
    pub(crate) depth_test: bool,
    /// Depth written.
    pub(crate) depth_write: bool,
    /// A translucent surface drawn after a depth pre-pass of its own (M21 21.50): the blended
    /// draw's state, or (not blended, depth written) the pre-pass draw's.
    pub(crate) alpha_prepass: bool,
}

impl SurfaceState {
    /// An opaque surface: back faces culled, depth tested and written.
    pub(crate) const OPAQUE: Self = Self {
        cull: CullMode::Back,
        blend: BlendMode::Opaque,
        depth_test: true,
        depth_write: true,
        alpha_prepass: false,
    };

    /// The state `material` draws with.
    pub(crate) fn of(material: &Material) -> Self {
        Self {
            cull: cull_mode(material.cull),
            blend: blend_mode(material.alpha_mode),
            depth_test: material.depth_test,
            depth_write: material.writes_depth(),
            alpha_prepass: material.depth_prepass(),
        }
    }

    /// The state of a translucent surface's depth pre-pass draw (M21 21.50): opaque, depth
    /// tested and written, no colour; `None` without one.
    pub(crate) fn depth_prepass(self) -> Option<Self> {
        (self.alpha_prepass && self.blended()).then_some(Self {
            blend: BlendMode::Opaque,
            depth_write: true,
            ..self
        })
    }

    /// Writes colour (all but a depth pre-pass draw).
    pub(crate) fn writes_color(self) -> bool {
        self.blended() || !self.alpha_prepass
    }

    /// Blended over what is behind: drawn after the opaque surfaces, back to front.
    pub(crate) fn blended(self) -> bool {
        self.blend != BlendMode::Opaque
    }

    /// Drawn into the depth prepass: opaque, depth tested and written.
    pub(crate) fn prepass(self) -> bool {
        !self.blended() && self.depth_test && self.depth_write && !self.alpha_prepass
    }
}

/// The graphics layer's culling for a material's.
pub(crate) fn cull_mode(cull: FaceCull) -> CullMode {
    match cull {
        FaceCull::Back => CullMode::Back,
        FaceCull::Front => CullMode::Front,
        FaceCull::Disabled => CullMode::None,
    }
}

/// The graphics layer's blending for an alpha mode: the program premultiplies `Blend` and
/// `Additive` colour by alpha, and `Premultiplied` colour arrives so.
fn blend_mode(mode: AlphaMode) -> BlendMode {
    match mode {
        AlphaMode::Opaque | AlphaMode::Mask { .. } => BlendMode::Opaque,
        AlphaMode::Blend | AlphaMode::Premultiplied => BlendMode::PremultipliedAlpha,
        AlphaMode::Additive => BlendMode::Additive,
        AlphaMode::Modulate => BlendMode::Multiply,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use concordia_assets::DepthWrite;

    fn with(alpha_mode: AlphaMode) -> Material {
        Material {
            alpha_mode,
            ..Material::default()
        }
    }

    #[test]
    fn the_default_material_is_opaque() {
        assert_eq!(SurfaceState::of(&Material::default()), SurfaceState::OPAQUE);
        assert!(SurfaceState::OPAQUE.prepass());
    }

    #[test]
    fn blend_modes_map_to_the_graphics_layer() {
        let blend = |m| SurfaceState::of(&with(m)).blend;
        assert_eq!(blend(AlphaMode::Mask { cutoff: 0.5 }), BlendMode::Opaque);
        assert_eq!(blend(AlphaMode::Blend), BlendMode::PremultipliedAlpha);
        assert_eq!(
            blend(AlphaMode::Premultiplied),
            BlendMode::PremultipliedAlpha
        );
        assert_eq!(blend(AlphaMode::Additive), BlendMode::Additive);
    }

    #[test]
    fn translucent_modes_write_no_depth_by_default_and_skip_the_prepass() {
        for mode in [
            AlphaMode::Blend,
            AlphaMode::Additive,
            AlphaMode::Premultiplied,
        ] {
            let s = SurfaceState::of(&with(mode));
            assert!(s.blended() && !s.depth_write && !s.prepass(), "{mode:?}");
        }
    }

    #[test]
    fn depth_settings_override_the_mode() {
        let forced = Material {
            alpha_mode: AlphaMode::Additive,
            depth_write: DepthWrite::On,
            ..Material::default()
        };
        assert!(SurfaceState::of(&forced).depth_write);
        let overlay = Material {
            depth_test: false,
            ..Material::default()
        };
        assert!(
            !SurfaceState::of(&overlay).prepass(),
            "untested surfaces leave the prepass"
        );
        let unwritten = Material {
            depth_write: DepthWrite::Off,
            ..Material::default()
        };
        assert!(!SurfaceState::of(&unwritten).prepass());
    }

    /// The forward key grew from two flags to a `SurfaceState` (M21 21.12): deriving it and
    /// looking a pipeline up per draw costs no more than the two flags did (within noise).
    #[test]
    fn the_per_draw_key_costs_what_the_flags_did() {
        use crate::pipelines::Geometry;
        use crate::shape::ProgramShape;
        use std::collections::BTreeMap;
        use std::hint::black_box;
        use std::time::Instant;

        let materials: Vec<Material> = [
            AlphaMode::Opaque,
            AlphaMode::Mask { cutoff: 0.5 },
            AlphaMode::Blend,
            AlphaMode::Additive,
        ]
        .into_iter()
        .flat_map(|m| [FaceCull::Back, FaceCull::Disabled].map(|cull| Material { cull, ..with(m) }))
        .collect();
        let shape: Option<ProgramShape> = None;
        let mut old: BTreeMap<(u8, bool, bool, Option<ProgramShape>, Geometry), u32> =
            BTreeMap::new();
        let mut new: BTreeMap<(u8, SurfaceState, Option<ProgramShape>, Geometry), u32> =
            BTreeMap::new();
        for (i, m) in materials.iter().enumerate() {
            let flags = (
                m.cull == FaceCull::Disabled,
                m.alpha_mode == AlphaMode::Blend,
            );
            old.insert(
                (1, flags.0, flags.1, shape.clone(), Geometry::Mesh),
                i as u32,
            );
            new.insert(
                (1, SurfaceState::of(m), shape.clone(), Geometry::Mesh),
                i as u32,
            );
        }
        const DRAWS: usize = 200_000;
        let time = |f: &dyn Fn(&Material) -> u32| {
            (0..5)
                .map(|_| {
                    let start = Instant::now();
                    let mut sum = 0u32;
                    for i in 0..DRAWS {
                        sum = sum.wrapping_add(f(black_box(&materials[i % materials.len()])));
                    }
                    black_box(sum);
                    start.elapsed()
                })
                .min()
                .unwrap_or_default()
        };
        let before = time(&|m| {
            let key = (
                1,
                m.cull == FaceCull::Disabled,
                m.alpha_mode == AlphaMode::Blend,
                None,
                Geometry::Mesh,
            );
            old[&key]
        });
        let after = time(&|m| new[&(1, SurfaceState::of(m), None, Geometry::Mesh)]);
        assert!(
            after.as_secs_f64() <= before.as_secs_f64() * 1.5 + 1e-3,
            "per-draw key and lookup: {after:?} for {DRAWS} draws, was {before:?}"
        );
    }

    #[test]
    fn cull_maps_each_face() {
        assert_eq!(cull_mode(FaceCull::Back), CullMode::Back);
        assert_eq!(cull_mode(FaceCull::Front), CullMode::Front);
        assert_eq!(cull_mode(FaceCull::Disabled), CullMode::None);
    }
}
