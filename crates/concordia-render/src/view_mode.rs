//! Debug views of what the renderer does (`capture.screenshot` / `viewport.overlays` `view_mode`).

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

/// A view GI draws itself (`gi_view.slang`'s modes, in this order).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GiView {
    SurfaceCache,
    Cards,
    DistanceFields,
    /// The radiance cache's irradiance at each surface (M9 9.9c).
    RadianceCache,
}

/// How the scene is drawn: the lit image, or a debug view of one input or cost.
#[allow(non_camel_case_types)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, Reflect)]
pub enum ViewMode {
    /// The final lit image.
    #[default]
    lit,
    /// Base color and emission without lighting.
    unlit,
    /// Triangle edges only, hidden ones included.
    wireframe,
    /// Shading normals as colors (x, y, z → red, green, blue).
    normals,
    /// Base color only.
    albedo,
    /// Roughness in green, metallic in blue.
    roughness_metallic,
    /// How many surfaces each pixel shades (brighter: more).
    overdraw,
    /// The lit image tinted by shadow cascade (red, green, blue, yellow from near to far).
    shadow_cascades,
    /// Lights per cluster as a heat map (blue: none, green: 8, red: 16 or more).
    light_clusters,
    /// Closures per pixel as a heat map (blue: one, green: four, red: eight).
    closures,
    /// Haze weight (white: all haze).
    haze,
    /// Fuzz (sheen) color.
    fuzz,
    /// Subsurface wrap per channel (brighter: light reaches further past the terminator).
    subsurface,
    /// Thin-film thickness (white: 1000 nm or more).
    thin_film,
    /// Level of detail: hue by simulation LOD (white none; green to red for 0–3), instanced dimmed.
    lod,
    /// One color per meshlet (ADR-0100); surfaces off the meshlet path are grey.
    meshlets,
    /// One color per triangle.
    triangles,
    /// Motion vectors: black where still, hue by screen direction, brighter with length (full
    /// at 16 pixels).
    motion,
    /// Meshlets tinted by the culling pass that drew them: pass 1 green, pass 2 orange (two-pass
    /// occlusion, M4 4.4b); M1 draws grey.
    occlusion,
    /// The HZB's finest level as grey depth (brighter: nearer); black when the frame has no HZB.
    hzb,
    /// The lit image tinted by the virtual-shadow-map page each pixel reads (one colour per
    /// physical page, page borders dark); untinted without virtual shadow maps (M4 4.7).
    vsm_pages,
    /// The lit image tinted by the clipmap level each pixel reads (a hue per level, magenta where it
    /// fell back to a coarser level).
    vsm_levels,
    /// The lit image tinted by the page's cache state: yellow drawn this frame, green kept from an
    /// earlier frame, blue with a dynamic layer.
    vsm_cache,
    /// The sun's visibility alone: white lit, black shadowed (CSM or VSM; not tonemapped).
    shadow_mask,
    /// The camera prepass's normals target, coloured as `normals` (M9 9.0b4; the prepass runs
    /// with normals for it).
    prepass_normals,
    /// Photon's surface cache: the lit radiance its cards hold under each pixel, magenta where no
    /// card covers it (M9 9.9b; black under other GI).
    surface_cache,
    /// Photon's cards: a colour per card covering each pixel, dark grey where none does.
    cards,
    /// Photon's global distance field, traced from the camera: its normal where a ray hits, as
    /// `normals` colours it; black where none does.
    distance_fields,
    /// The diffuse GI irradiance each pixel receives (Photon's screen gather, or the probes'),
    /// shown as a white surface would reflect it; black with GI off.
    screen_gather,
    /// Indirect light only: GI's diffuse and reflections (the environment's where GI is off),
    /// without direct light or emission.
    gi_only,
    /// Photon's radiance cache: the irradiance its probes hold at each surface (what a gather
    /// ray ending there reads), shown as a white surface would reflect it and tinted by cascade
    /// (warm the fine one near the camera, cool the coarse one), magenta where it doesn't reach
    /// (M9 9.9c; black under other GI or with the cache off).
    radiance_cache,
    /// How many particles cover each pixel (brighter: more), the scene left out (M11 11.8.3).
    vfx_overdraw,
    /// The lit image in grey, tinted by what the transmittance layers let through to each pixel
    /// from the sun and the shadowed local lights (M10 10.8): grey where no blended caster stands
    /// before a light, coloured under tinted glass, darker under denser glass.
    shadow_transmittance,
    /// A checker in the first UV set's space (8 cells per unit, tinted by u and v), so
    /// stretching, seams and missing UVs show (M5 5.0).
    uv,
    /// Texels per metre of each surface's first texture (through its slot's set, transform or
    /// projection) against 512: green on target, blue under (a quarter or less), red over (four
    /// times or more); grey without a texture (M5 5.0).
    texel_density,
    /// Bloom's chain alone, before it is composited (M16 16.7a): what bloom would add to the lit
    /// image under the camera's threshold, knee and radius, whatever its intensity; tonemapped.
    bloom,
    /// The lit frame with auto-exposure's metering histogram over it (M16 16.7a): 64 bins of
    /// log2 luminance as EV100, the low and high percentiles, the metered target and the adapted
    /// EV; tonemapped. Under Manual exposure only the camera's EV is marked.
    exposure_histogram,
    /// Depth of field's signed circle of confusion (M16 16.7a): near (in front of the focus)
    /// orange, far blue, brighter as the circle grows to its limit, black in focus; not
    /// tonemapped, not resolved.
    coc,
    /// A checker in the second UV set's space (64 cells per unit, tinted by u and v), so a
    /// unique (lightmap) set's charts, stretching and seams show; flat magenta on a mesh without
    /// a second set (M15 15.4a).
    uv1,
}

/// A post effect's own output, drawn by the post stack over the lit scene (M16 16.7a).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PostView {
    /// Bloom's chain, before the composite.
    Bloom,
    /// The metering histogram over the lit frame.
    ExposureHistogram,
    /// The circle of confusion.
    Coc,
}

impl PostView {
    /// Whether the temporal resolve runs under it (the CoC is this frame's raw data).
    pub(crate) fn resolves(self) -> bool {
        self != Self::Coc
    }
}

impl ViewMode {
    /// The mode number `forward.slang` switches on.
    pub(crate) fn shader_index(self) -> u32 {
        self as u32
    }

    /// Whether the image is tonemapped (debug data is shown as is, clamped).
    pub(crate) fn tonemapped(self) -> bool {
        matches!(
            self,
            Self::lit
                | Self::shadow_cascades
                | Self::light_clusters
                | Self::vsm_pages
                | Self::vsm_levels
                | Self::vsm_cache
                | Self::surface_cache
                | Self::screen_gather
                | Self::gi_only
                | Self::radiance_cache
                | Self::shadow_transmittance
                | Self::bloom
                | Self::exposure_histogram
        )
    }

    /// The post effect this view shows, if it is a post view (its scene is drawn as `lit`).
    pub(crate) fn post_view(self) -> Option<PostView> {
        match self {
            Self::bloom => Some(PostView::Bloom),
            Self::exposure_histogram => Some(PostView::ExposureHistogram),
            Self::coc => Some(PostView::Coc),
            _ => None,
        }
    }

    /// The mode the scene's passes draw in: `lit` under a post view, else this mode.
    pub(crate) fn scene_mode(self) -> Self {
        match self.post_view() {
            Some(_) => Self::lit,
            None => self,
        }
    }

    /// Whether the temporal resolve runs (the lit image and the post views over it; debug data
    /// shows this frame's raw values).
    pub(crate) fn resolves(self) -> bool {
        match self.post_view() {
            Some(post) => post.resolves(),
            None => self == Self::lit,
        }
    }

    /// Whether GI draws this view into a texture the forward pass shows (Photon's views).
    pub(crate) fn gi_view(self) -> Option<GiView> {
        match self {
            Self::surface_cache => Some(GiView::SurfaceCache),
            Self::cards => Some(GiView::Cards),
            Self::distance_fields => Some(GiView::DistanceFields),
            Self::radiance_cache => Some(GiView::RadianceCache),
            _ => None,
        }
    }

    /// Whether the camera's clear colour shows where nothing is drawn (else black: `gi_only`, as
    /// the path tracer's indirect-only references show it; M9 9.6c).
    pub(crate) fn shows_clear(self) -> bool {
        self != Self::gi_only
    }

    /// Whether Sparx's particles are simulated and drawn (M11 11.8: the lit, unlit, `gi_only`,
    /// `overdraw` and `vfx_overdraw` views).
    pub(crate) fn draws_particles(self) -> bool {
        matches!(
            self,
            Self::lit | Self::unlit | Self::gi_only | Self::overdraw | Self::vfx_overdraw
        )
    }

    /// Whether particles draw as overdraw counts: each covering particle adds one step.
    pub(crate) fn counts_particles(self) -> bool {
        matches!(self, Self::overdraw | Self::vfx_overdraw)
    }

    /// Whether the environment's sky is drawn behind the scene.
    pub(crate) fn draws_sky(self) -> bool {
        matches!(
            self,
            Self::lit
                | Self::unlit
                | Self::shadow_cascades
                | Self::light_clusters
                | Self::vsm_pages
                | Self::vsm_levels
                | Self::vsm_cache
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Post views show HDR light, so they go through the camera's tonemapper like `lit` (M10's
    /// `tonemapped()` rule); their scene is drawn lit.
    #[test]
    fn post_view_modes_are_tonemapped_correctly() {
        assert!(ViewMode::bloom.tonemapped(), "bloom shows HDR light");
        assert_eq!(ViewMode::bloom.post_view(), Some(PostView::Bloom));
        assert_eq!(ViewMode::bloom.scene_mode(), ViewMode::lit);
        assert!(ViewMode::bloom.scene_mode().tonemapped());
        assert!(
            ViewMode::exposure_histogram.tonemapped(),
            "drawn over the lit frame"
        );
        assert_eq!(
            ViewMode::exposure_histogram.post_view(),
            Some(PostView::ExposureHistogram)
        );
        assert!(!ViewMode::coc.tonemapped(), "the CoC is data, shown as is");
        assert_eq!(ViewMode::coc.post_view(), Some(PostView::Coc));
        for mode in [ViewMode::exposure_histogram, ViewMode::coc] {
            assert_eq!(mode.scene_mode(), ViewMode::lit, "{mode:?}");
        }
    }

    /// The lit image and the post views over it resolve; the CoC and debug views show raw data.
    #[test]
    fn only_lit_views_resolve() {
        for mode in [ViewMode::lit, ViewMode::bloom, ViewMode::exposure_histogram] {
            assert!(mode.resolves(), "{mode:?}");
        }
        for mode in [
            ViewMode::coc,
            ViewMode::normals,
            ViewMode::motion,
            ViewMode::unlit,
        ] {
            assert!(!mode.resolves(), "{mode:?}");
        }
    }

    /// Every other view is its own scene mode and shows no post effect.
    #[test]
    fn other_views_are_not_post_views() {
        for mode in [
            ViewMode::lit,
            ViewMode::motion,
            ViewMode::normals,
            ViewMode::texel_density,
        ] {
            assert_eq!(mode.post_view(), None, "{mode:?}");
            assert_eq!(mode.scene_mode(), mode, "{mode:?}");
        }
    }
}
