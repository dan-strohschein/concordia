//! Photon's world-space radiance cache (M9 9.6c, P2): M4's probe volume, as cascades round the
//! camera (a fine one near it inside the probes' usual coarse one), over GI's proxy scene. The
//! final gather's rays stop at `reach` where the cache covers their end and read the probes there
//! (`shaders/radiance_cache.slang`), so long rays aren't traced and far light arrives
//! pre-integrated. Probe GI itself (the low tier) runs the same volume on its own.

use concordia_assets::{AssetRef, Material, MeshData};
use concordia_core::math::Vec3;

use crate::RenderError;
use crate::gi::probe_volume::{ProbeVolume, VolumeFrame};
use crate::gi::scene::Walk;
use crate::gi::scene_gpu::{RayScene, SharedScene};
use crate::gi::technique::GiFrame;
use crate::gi::{GiPasses, GiScene, GiSettings, Slot};

/// Most cascades a cache holds (`radiance_cache.slang`'s `CACHE_MAX_CASCADES`).
pub(crate) const MAX_CASCADES: usize = 4;

/// The cache's cascades (finest first) and how far a gather ray goes before it ends in them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct CacheSettings {
    pub cascades: [GiSettings; 2],
    /// Metres a gather ray travels before it reads the cache.
    pub reach: f32,
}

impl Default for CacheSettings {
    fn default() -> Self {
        let fine = GiSettings {
            rays: 128,
            probes: [32, 16, 32],
            spacing: 0.5,
            ..GiSettings::default()
        };
        Self {
            cascades: [fine, GiSettings::default()],
            reach: 1.0,
        }
    }
}

impl CacheSettings {
    /// Refuses cascades out of range, or a reach that isn't finite and positive.
    pub(crate) fn validate(&self) -> Result<(), RenderError> {
        for c in &self.cascades {
            c.validate()?;
        }
        if !(self.reach.is_finite() && self.reach > 0.0) {
            return Err(RenderError::InvalidSettings(format!(
                "radiance cache: reach {} must be finite and positive",
                self.reach
            )));
        }
        Ok(())
    }
}

/// The frame-graph names of each cascade's update passes.
const PASSES: [[&str; 3]; 2] = [
    ["gi.cache0.trace", "gi.cache0.blend", "gi.cache0.finish"],
    ["gi.cache1.trace", "gi.cache1.blend", "gi.cache1.finish"],
];

/// The cache: its proxy scene, cascades and lookup table.
pub(crate) struct RadianceCache {
    settings: CacheSettings,
    scene: GiScene,
    /// It in GPU memory: one for the cascades and Photon's tracers.
    shared: SharedScene,
    /// It for ray queries this frame (none without them or instances).
    rays: Option<RayScene>,
    cascades: Vec<ProbeVolume>,
    table: Slot,
}

impl RadianceCache {
    /// A cache with `settings` (Photon's own, valid; checked in debug builds); GPU state is made on
    /// the first frame.
    pub(crate) fn new(settings: CacheSettings) -> Self {
        debug_assert!(settings.validate().is_ok(), "{settings:?}");
        let shared = SharedScene::default();
        Self {
            settings,
            scene: GiScene::default(),
            cascades: settings
                .cascades
                .iter()
                .map(|c| ProbeVolume::over(shared.clone(), *c))
                .collect(),
            table: Slot::default(),
            shared,
            rays: None,
        }
    }

    /// Whether mesh `reference` has its proxy.
    pub(crate) fn holds(&self, reference: &AssetRef) -> bool {
        self.scene.has_mesh(reference)
    }

    /// Takes a mesh (its proxy).
    pub(crate) fn add_mesh(
        &mut self,
        reference: &AssetRef,
        mesh: &MeshData,
    ) -> Result<(), RenderError> {
        self.scene
            .add_mesh(reference, mesh)
            .map_err(|e| RenderError::InvalidSettings(format!("{reference}: {e}")))
    }

    /// Drops mesh `reference`'s proxy.
    pub(crate) fn forget_mesh(&mut self, reference: &AssetRef) {
        self.scene.remove_mesh(reference);
    }

    /// Takes a material (its mean look).
    pub(crate) fn add_material(&mut self, reference: &AssetRef, material: &Material) {
        self.scene.add_material(reference, material);
    }

    /// This frame's cascade updates (each settled at once when it resets) and the lookup table's
    /// bindless index, under `sky` (physical SH9).
    pub(crate) fn prepare(
        &mut self,
        frame: &GiFrame<'_>,
        sky: Option<[Vec3; 9]>,
    ) -> Result<(GiPasses, u32), RenderError> {
        let regions = self.cascades.iter().map(|c| c.region(frame.camera));
        let regions: Vec<_> = regions.collect();
        let changed = self
            .scene
            .place(frame.world, frame.kinds, Walk::on(frame.device), &regions)
            .changed;
        let refs = self.shared.sync(frame.device, &self.scene)?;
        let placed = !self.scene.accel().instances().is_empty();
        self.rays = refs.rays().filter(|_| placed);
        let mut passes = GiPasses::new();
        for (volume, names) in self.cascades.iter_mut().zip(PASSES) {
            let update = volume.prepare(
                VolumeFrame {
                    device: frame.device,
                    compiler: frame.compiler,
                    world: frame.world,
                    camera: frame.camera,
                    sky,
                    changed: changed.clone(),
                },
                &self.scene,
            )?;
            passes.extend(names.into_iter().zip(update.into_iter().map(|(_, c)| c)));
        }
        let table = self.table_rows()?;
        self.table
            .write(frame.device, &words(&table), "radiance cache table")?;
        Ok((passes, self.table.index()))
    }

    /// Every drawn instance's proxy for ray queries this frame (after `prepare`; `None` without
    /// them or instances).
    pub(crate) fn rays(&self) -> Option<RayScene> {
        self.rays
    }

    /// The draws ray queries will see this frame, by instance (`None` without them or draws);
    /// known before `prepare`.
    pub(crate) fn will_trace(&self, frame: &GiFrame<'_>) -> Option<Vec<u32>> {
        let hardware = Walk::on(frame.device) == Walk::Hardware;
        let traced = hardware.then(|| self.scene.placed_draws(frame.world, frame.kinds));
        traced.filter(|draws| !draws.is_empty())
    }

    /// The lookup table over the cascades' parameter blocks.
    fn table_rows(&self) -> Result<Vec<[u32; 4]>, RenderError> {
        debug_assert!(self.cascades.len() <= MAX_CASCADES);
        let params = self
            .cascades
            .iter()
            .map(|volume| {
                volume.params_index().ok_or_else(|| {
                    RenderError::InvalidSettings(
                        "radiance cache: a cascade has no probes yet".into(),
                    )
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(table_rows(self.settings.reach, &params))
    }
}

/// A lookup table `radiance_cache.slang` reads: (cascade count, `reach`), then each cascade's
/// parameter block, finest first. Probe GI's one volume makes a table too (M9 9.8b1), so the
/// froxel lighting volume reads either.
pub(crate) fn table_rows(reach: f32, params: &[u32]) -> Vec<[u32; 4]> {
    std::iter::once([params.len() as u32, reach.to_bits(), 0, 0])
        .chain(params.iter().map(|&p| [p, 0, 0, 0]))
        .collect()
}

/// The table's bytes.
pub(crate) fn words(rows: &[[u32; 4]]) -> Vec<u8> {
    rows.iter()
        .flatten()
        .flat_map(|w| w.to_le_bytes())
        .collect()
}
