//! Photon's world-space radiance cache (M9 9.6c, P2): M4's probe volume, as cascades round the
//! camera (a fine one near it inside the probes' usual coarse one), over GI's proxy scene. The
//! final gather's rays stop at `reach` where the cache covers their end and read the probes there
//! (`shaders/radiance_cache.slang`), so long rays aren't traced and far light arrives
//! pre-integrated. Probe GI itself (the low tier) runs the same volume on its own.

use concordia_assets::{AssetRef, Material, MeshData};
use concordia_core::math::Vec3;

use crate::RenderError;
use crate::gi::probe_technique::instances;
use crate::gi::probe_volume::{ProbeVolume, VolumeFrame};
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
            center: None,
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
    cascades: Vec<ProbeVolume>,
    table: Slot,
}

impl RadianceCache {
    /// A cache with `settings` (Photon's own, valid; checked in debug builds); GPU state is made on
    /// the first frame.
    pub(crate) fn new(settings: CacheSettings) -> Self {
        debug_assert!(settings.validate().is_ok(), "{settings:?}");
        Self {
            settings,
            scene: GiScene::default(),
            cascades: settings
                .cascades
                .iter()
                .map(|c| ProbeVolume::new(*c))
                .collect(),
            table: Slot::default(),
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
        let changed = self.scene.update(&instances(frame.world)).changed;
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

    /// The lookup table: (cascades, reach), then each cascade's parameter block.
    fn table_rows(&self) -> Result<Vec<[u32; 4]>, RenderError> {
        debug_assert!(self.cascades.len() <= MAX_CASCADES);
        let mut rows = vec![[
            self.cascades.len() as u32,
            self.settings.reach.to_bits(),
            0,
            0,
        ]];
        for volume in &self.cascades {
            let params = volume.params_index().ok_or_else(|| {
                RenderError::InvalidSettings("radiance cache: a cascade has no probes yet".into())
            })?;
            rows.push([params, 0, 0, 0]);
        }
        Ok(rows)
    }
}

fn words(rows: &[[u32; 4]]) -> Vec<u8> {
    rows.iter()
        .flatten()
        .flat_map(|w| w.to_le_bytes())
        .collect()
}
