//! Probe GI as a [`Technique`] (M4 4.8; behind the seam since M9 9.0b2): its scene and probes, and
//! each frame's inputs from the render world.

use std::collections::BTreeSet;

use concordia_assets::{AssetRef, Material, MeshData};
use concordia_core::id::EntityId;
use concordia_core::math::{Mat4, UVec3, Vec3};

use super::technique::{GiFrame, Prepared, ScreenInputs, Technique};
use super::{GiInputs, GiInstance, GiLight, GiProbes, GiScene, GiSettings, GiSun, ProbeGrid};
use crate::{PunctualKind, RenderError, RenderWorld};

/// Updates run at once when the lattice resets (each adds a bounce): the first `WARMUP_FAST` with
/// hysteresis 0.5, then until `WARMUP_SETTLE` with 0.9, then the steady weight, so the round-robin
/// frames after it start from quiet distance moments (noisy ones let light through thin walls).
const WARMUP: u32 = 40;
const WARMUP_FAST: u32 = 20;
const WARMUP_SETTLE: u32 = 32;
/// Updates that relocate the probes near geometry that moved (M9 9.0b5): relocation reads one
/// update's rotated rays, so a few in a row settle the offsets.
const RELOCATE_UPDATES: u32 = 8;

/// DDGI-style probes around the camera (`[render] gi = "probes"`).
#[derive(Default)]
pub(crate) struct ProbeTechnique {
    settings: GiSettings,
    scene: GiScene,
    probes: Option<GiProbes>,
    frame: u32,
    /// Lights seen last frame (new ones are light events).
    lights: BTreeSet<EntityId>,
    /// Bounds of geometry that moved, and the updates left to relocate the probes near them.
    moved: Vec<((Vec3, Vec3), u32)>,
}

impl ProbeTechnique {
    /// Probes with `settings` (validated by the caller); GPU state is made on the first frame.
    pub(crate) fn new(settings: GiSettings) -> Self {
        Self {
            settings,
            ..Self::default()
        }
    }
}

impl Technique for ProbeTechnique {
    fn name(&self) -> &'static str {
        "probes"
    }

    fn configure(&mut self, settings: &GiSettings) {
        self.settings = *settings;
    }

    fn holds_mesh(&self, reference: &AssetRef) -> bool {
        self.scene.has_mesh(reference)
    }

    fn add_mesh(&mut self, reference: &AssetRef, mesh: &MeshData) -> Result<(), RenderError> {
        self.scene
            .add_mesh(reference, mesh)
            .map_err(|e| RenderError::InvalidSettings(e.to_string()))
    }

    fn add_material(&mut self, reference: &AssetRef, material: &Material) {
        self.scene.add_material(reference, material);
    }

    fn ray_queries(&self) -> bool {
        self.probes.as_ref().is_some_and(GiProbes::ray_queries)
    }

    /// Probes trace the scene, not the screen.
    fn needs(&self) -> ScreenInputs {
        ScreenInputs::default()
    }

    /// This frame's probe update and the parameter block's bindless index for sampling.
    fn prepare(&mut self, frame: &GiFrame<'_>) -> Result<Option<Prepared>, RenderError> {
        let GiFrame {
            device,
            compiler,
            world,
            camera,
            sky,
        } = *frame;
        if self.probes.is_none() {
            self.probes = Some(GiProbes::new(device, compiler)?);
        }
        let instances: Vec<GiInstance> = world
            .draws
            .iter()
            .map(|d| GiInstance {
                mesh: d.mesh.clone(),
                material: d.material.clone(),
                world: d.world,
            })
            .collect();
        let changed = self.scene.update(&instances).changed;
        self.moved
            .extend(changed.into_iter().map(|b| (b, RELOCATE_UPDATES)));
        let mut inputs = self.inputs(world, camera, sky);
        self.age_moved();
        self.frame = self.frame.wrapping_add(1);
        let Some(probes) = self.probes.as_mut() else {
            return Ok(None);
        };
        if probes.resets_for(&inputs.grid) {
            // The warm-up relocates every probe, so nothing moved is left to relocate.
            self.moved.clear();
            inputs.moved.clear();
            // A new lattice starts dark: settle it now, so this frame (and a capture) sees
            // converged bounces rather than one.
            for k in 0..WARMUP {
                // Fast first (each update adds a bounce), then slower to average the noise.
                let hysteresis = match k {
                    k if k < WARMUP_FAST => 0.5,
                    k if k < WARMUP_SETTLE => 0.9,
                    _ => super::BASE_HYSTERESIS,
                };
                let warm = GiInputs {
                    frame: inputs.frame.wrapping_add(k),
                    hysteresis,
                    relocate: true,
                    ..inputs.clone()
                };
                probes.update(device, &self.scene, &warm)?;
            }
        }
        let passes = probes.prepare(device, &self.scene, &inputs)?;
        Ok(Some(Prepared {
            passes,
            params: Some(probes.params_index()),
        }))
    }
}

impl ProbeTechnique {
    /// Counts one update off each moved bound, forgetting those done.
    fn age_moved(&mut self) {
        self.moved.retain_mut(|(_, left)| {
            *left -= 1;
            *left > 0
        });
    }

    /// The update's inputs from the render world and the camera.
    fn inputs(
        &mut self,
        world: &RenderWorld,
        camera: &Mat4,
        sky: Option<([[f32; 3]; 9], f32)>,
    ) -> GiInputs {
        let lights: BTreeSet<EntityId> = world.punctual.iter().map(|l| l.entity).collect();
        let light_events = world
            .punctual
            .iter()
            .filter(|l| !self.lights.contains(&l.entity))
            .map(|l| l.position)
            .collect();
        self.lights = lights;
        GiInputs {
            grid: grid(&self.settings, camera),
            rays: self.settings.rays,
            frame: self.frame,
            sun: world.lights.first().map(|l| GiSun {
                direction: l.direction,
                illuminance: Vec3::from(l.light.color) * l.light.illuminance_lux,
            }),
            lights: world.punctual.iter().map(gi_light).collect(),
            sky: sky.map(|(sh, intensity)| sh.map(|c| Vec3::from(c) * intensity)),
            light_events,
            hysteresis: super::BASE_HYSTERESIS,
            relocate: false,
            moved: self.moved.iter().map(|(b, _)| *b).collect(),
        }
    }
}

/// A punctual light in GI's physical units.
fn gi_light(l: &crate::PunctualLight) -> GiLight {
    let spot = match l.kind {
        PunctualKind::Point => (0.0, 1.0),
        PunctualKind::Spot { inner, outer } => {
            let cone = concordia_render_types::SpotCone::new(inner, outer);
            (cone.scale, cone.offset)
        }
    };
    GiLight {
        position: l.position,
        range: l.range,
        direction: l.direction,
        intensity: Vec3::from(l.color) * crate::lighting::candela(l.intensity_lumens),
        spot,
        shadowed: l.shadows.is_some(),
    }
}

/// The lattice: centred on the settings' centre, else ahead of the camera where its view meets
/// the ground (within half the volume), snapped to the spacing.
fn grid(s: &super::GiSettings, camera: &Mat4) -> ProbeGrid {
    let counts = UVec3::from(s.probes);
    let half = (counts.as_vec3() - Vec3::ONE) * 0.5 * s.spacing;
    let center = match s.center {
        Some(c) => Vec3::from(c),
        None => {
            let eye = camera.w_axis.truncate();
            let forward = (-camera.z_axis.truncate()).normalize_or(Vec3::NEG_Z);
            let reach = half.x.min(half.z);
            let to_ground = if forward.y < -0.05 {
                eye.y / -forward.y
            } else {
                reach
            };
            eye + forward * to_ground.clamp(0.0, reach)
        }
    };
    let origin = ((center - half) / s.spacing).round() * s.spacing;
    ProbeGrid {
        origin,
        counts,
        spacing: s.spacing,
    }
}
