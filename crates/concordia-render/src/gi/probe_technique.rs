//! Probe GI as a [`Technique`] (M4 4.8; behind the seam since M9 9.0b2): its scene and one probe
//! volume, fed each frame from the render world.

use concordia_assets::{AssetRef, Material, MeshData};

use super::photon::radiance_cache::{table_rows, words};
use super::probe_volume::{ProbeVolume, VolumeFrame};
use super::technique::{GiFrame, Prepared, ScreenInputs, Technique};
use super::{GiInstance, GiScene, GiSettings, Slot};
use crate::RenderError;

/// DDGI-style probes around the camera (`[render] gi = "probes"`).
#[derive(Default)]
pub(crate) struct ProbeTechnique {
    scene: GiScene,
    volume: ProbeVolume,
    /// The volume as a one-cascade radiance cache table (M9 9.8b1: the froxel lighting volume's
    /// source).
    table: Slot,
}

impl ProbeTechnique {
    /// Probes with `settings` (validated by the caller); GPU state is made on the first frame.
    pub(crate) fn new(settings: GiSettings) -> Self {
        Self {
            scene: GiScene::default(),
            volume: ProbeVolume::new(settings),
            table: Slot::default(),
        }
    }
}

impl Technique for ProbeTechnique {
    fn name(&self) -> &'static str {
        "probes"
    }

    fn configure(&mut self, settings: &GiSettings) {
        self.volume.configure(settings);
    }

    fn holds_mesh(&self, reference: &AssetRef) -> bool {
        self.scene.has_mesh(reference)
    }

    fn add_mesh(&mut self, reference: &AssetRef, mesh: &MeshData) -> Result<(), RenderError> {
        self.scene
            .add_mesh(reference, mesh)
            .map_err(|e| RenderError::InvalidSettings(e.to_string()))
    }

    fn forget_mesh(&mut self, reference: &AssetRef) {
        self.scene.remove_mesh(reference);
    }

    fn add_material(&mut self, reference: &AssetRef, material: &Material) {
        self.scene.add_material(reference, material);
    }

    fn ray_queries(&self) -> bool {
        self.volume.ray_queries()
    }

    /// Probes trace the scene, not the screen.
    fn needs(&self) -> ScreenInputs {
        ScreenInputs::default()
    }

    /// This frame's probe update and the parameter block's bindless index for sampling.
    fn prepare(&mut self, frame: &GiFrame<'_>) -> Result<Option<Prepared>, RenderError> {
        let changed = self.scene.update(&instances(frame.world)).changed;
        let passes = self.volume.prepare(
            VolumeFrame {
                device: frame.device,
                compiler: frame.compiler,
                world: frame.world,
                camera: frame.camera,
                sky: frame.physical_sky(),
                changed,
            },
            &self.scene,
        )?;
        let Some(params) = self.volume.params_index() else {
            return Ok(None);
        };
        // No gather reads it, so it has no reach.
        let rows = table_rows(0.0, &[params]);
        self.table
            .write(frame.device, &words(&rows), "probe cache table")?;
        Ok(Some(Prepared {
            passes,
            screen_gi: None,
            screen_reflection: [None; 3],
            view: None,
            params: Some(params),
            radiance: Some(self.table.index()),
        }))
    }
}

/// The world's draws as GI's instances.
pub(crate) fn instances(world: &crate::RenderWorld) -> Vec<GiInstance> {
    world
        .draws
        .iter()
        .map(|d| GiInstance {
            mesh: d.mesh.clone(),
            material: d.material.clone(),
            world: d.world,
        })
        .collect()
}
