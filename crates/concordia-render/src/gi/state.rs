//! The renderer's GI: the technique `[render] gi` chose (M9 9.0b2), and what it did last frame.

use concordia_assets::{AssetRef, Material, MeshData};

use super::technique::{GiFrame, GiStats, Prepared, ScreenInputs, Technique, technique_for};
use super::{Gi, Resolved};
use crate::RenderError;

/// GI as the renderer runs it.
#[derive(Default)]
pub(crate) struct GiState {
    technique: Option<Box<dyn Technique>>,
    /// What the settings resolved to on the device (`None` before the first `set`).
    resolved: Option<Resolved>,
    stats: GiStats,
}

impl GiState {
    /// Chooses the technique, tier and volume for a device's `caps` (refusing settings out of
    /// range); a new technique or tier starts fresh, the same one takes the new settings.
    pub(crate) fn set(&mut self, gi: Gi, caps: &concordia_rhi::RhiCaps) -> Result<(), RenderError> {
        gi.settings.validate()?;
        let resolved = super::resolve(gi.technique, gi.tier, caps);
        let same = self
            .resolved
            .as_ref()
            .is_some_and(|r| (r.technique, r.tier) == (resolved.technique, resolved.tier));
        match (&mut self.technique, same) {
            (Some(running), true) => running.configure(&gi.settings),
            _ => self.technique = technique_for(&gi, caps).0,
        }
        self.resolved = Some(resolved);
        Ok(())
    }

    /// Runs `technique` instead of the one the settings chose (the seam's own tests).
    #[cfg(test)]
    pub(crate) fn plug(&mut self, technique: Box<dyn Technique>) {
        self.technique = Some(technique);
    }

    /// Whether the technique traces with ray queries.
    pub(crate) fn ray_queries(&self) -> bool {
        self.technique.as_ref().is_some_and(|t| t.ray_queries())
    }

    /// The screen inputs the technique reads (none while off).
    pub(crate) fn needs(&self) -> ScreenInputs {
        self.technique
            .as_ref()
            .map_or_else(ScreenInputs::default, |t| t.needs())
    }

    /// Whether GI has what it needs of mesh `reference` (always, while off).
    pub(crate) fn holds_mesh(&self, reference: &AssetRef) -> bool {
        self.technique
            .as_ref()
            .is_none_or(|t| t.holds_mesh(reference))
    }

    /// Gives GI a mesh (while on).
    pub(crate) fn add_mesh(
        &mut self,
        reference: &AssetRef,
        mesh: &MeshData,
    ) -> Result<(), RenderError> {
        match &mut self.technique {
            Some(t) => t.add_mesh(reference, mesh),
            None => Ok(()),
        }
    }

    /// Drops what GI holds of mesh `reference` (released).
    pub(crate) fn forget_mesh(&mut self, reference: &AssetRef) {
        if let Some(t) = &mut self.technique {
            t.forget_mesh(reference);
        }
    }

    /// Gives GI a material (while on).
    pub(crate) fn add_material(&mut self, reference: &AssetRef, material: &Material) {
        if let Some(t) = &mut self.technique {
            t.add_material(reference, material);
        }
    }

    /// This frame's GI passes and the parameter block's bindless index for sampling (`None` while
    /// off); records the stats.
    pub(crate) fn prepare(&mut self, frame: &GiFrame<'_>) -> Result<Option<Prepared>, RenderError> {
        let prepared = match &mut self.technique {
            Some(t) => t.prepare(frame)?,
            None => None,
        };
        self.stats = GiStats {
            technique: self
                .technique
                .as_ref()
                .map_or("off", |t| t.name())
                .to_owned(),
            ray_queries: self.ray_queries(),
            passes: prepared
                .iter()
                .flat_map(|p| p.passes.iter().map(|(name, _)| (*name).to_owned()))
                .collect(),
            photon: self.technique.as_ref().and_then(|t| t.photon_stats()),
            tier: self.resolved.as_ref().and_then(|r| r.tier),
            requested_tier: self.resolved.as_ref().and_then(|r| r.requested),
            tier_reason: self.resolved.as_ref().and_then(|r| r.reason.clone()),
        };
        Ok(prepared)
    }

    /// The technique's global distance field for Sparx's `scene_sdf` (M11 11.8.2).
    pub(crate) fn sdf_clipmap(
        &self,
    ) -> Option<(
        concordia_rhi::Buffer,
        concordia_sparx::interface::SdfClipmapInputs,
    )> {
        self.technique.as_ref().and_then(|t| t.sdf_clipmap())
    }

    /// The technique's surface cache, if it keeps one (M9 9.3b).
    pub(crate) fn surface_cache(
        &mut self,
    ) -> Option<&mut crate::gi::photon::surface_cache::SurfaceCache> {
        self.technique.as_mut().and_then(|t| t.surface_cache())
    }

    /// The technique's reflections texture of `lobe` and size (M9 9.7a; tests).
    #[cfg(test)]
    pub(crate) fn screen_reflection(
        &self,
        lobe: crate::gi::photon::gather::ReflectionLobe,
    ) -> Option<(concordia_rhi::Texture, (u32, u32))> {
        self.technique
            .as_ref()
            .and_then(|t| t.screen_reflection(lobe))
    }

    /// The technique's screen-space irradiance texture and size (M9 9.6a; tests).
    #[cfg(test)]
    pub(crate) fn screen_gi(&self) -> Option<(concordia_rhi::Texture, (u32, u32))> {
        self.technique.as_ref().and_then(|t| t.screen_gi())
    }

    /// What GI did last frame.
    pub(crate) fn stats(&self) -> &GiStats {
        &self.stats
    }

    /// Adds the passes the frame added for the technique beyond its own (the surface cache's).
    pub(crate) fn note_passes(&mut self, passes: &[&'static str]) {
        self.stats
            .passes
            .extend(passes.iter().map(|p| (*p).to_owned()));
    }
}
