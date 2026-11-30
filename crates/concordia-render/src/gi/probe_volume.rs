//! One probe volume driven frame by frame (M4 4.8; shared since M9 9.6c): its lattice placed from
//! the camera, warmed up when it resets, light events and relocation after moves. Probe GI runs
//! one over its scene; Photon's radiance cache runs a cascade of them over its proxies.

use std::collections::BTreeSet;

use concordia_core::id::EntityId;
use concordia_core::math::{Mat4, UVec3, Vec3};
use concordia_rhi::Device;
use concordia_shaders::ShaderCompiler;

use super::{GiInputs, GiLight, GiPasses, GiProbes, GiScene, GiSettings, GiSun, ProbeGrid};
use crate::{RenderError, RenderWorld};

/// Updates run at once when the lattice resets (each adds a bounce): the first `WARMUP_FAST` with
/// hysteresis 0.5, then until `WARMUP_SETTLE` with 0.9, then the steady weight, so the round-robin
/// frames after it start from quiet distance moments (noisy ones let light through thin walls).
const WARMUP: u32 = 40;
const WARMUP_FAST: u32 = 20;
const WARMUP_SETTLE: u32 = 32;
/// Updates that relocate the probes near geometry that moved (M9 9.0b5): relocation reads one
/// update's rotated rays, so a few in a row settle the offsets.
const RELOCATE_UPDATES: u32 = 8;
/// The steady weight of the old value while geometry moved within the last `RELOCATE_UPDATES`
/// updates: light the move lets in (a door opening) builds up bounce by bounce, and at the usual
/// weight the last fifth of it took dozens of frames (M9 9.10a1's dynamics gate).
const MOVED_HYSTERESIS: f32 = 0.5;
/// Updates a frame while geometry moved within the last `RELOCATE_UPDATES` (each adds a bounce;
/// the extra ones run at once, as the warm-up's do): one a frame left the bounce light a door lets
/// in at 87% after 8 frames even with no hysteresis (M9 9.10a1).
const MOVED_UPDATES: u32 = 3;
/// How far apart the extra updates' frame numbers are (their rays rotate by frame), so they don't
/// repeat the following frames' rays.
const EXTRA_FRAME_STRIDE: u32 = 0x9E37;

/// What a frame gives a volume.
pub(crate) struct VolumeFrame<'a> {
    pub device: &'a dyn Device,
    pub compiler: &'a dyn ShaderCompiler,
    pub world: &'a RenderWorld,
    pub camera: &'a Mat4,
    /// The sky's SH9 irradiance (physical), if any.
    pub sky: Option<[Vec3; 9]>,
    /// World bounds of what moved, came or went in `scene` this frame (`GiScene::update`).
    pub changed: Vec<(Vec3, Vec3)>,
}

/// A probe volume and its per-frame state.
#[derive(Default)]
pub(crate) struct ProbeVolume {
    settings: GiSettings,
    probes: Option<GiProbes>,
    frame: u32,
    /// Lights seen last frame (new ones are light events).
    lights: BTreeSet<EntityId>,
    /// Bounds of geometry that moved, and the updates left to relocate the probes near them.
    moved: Vec<((Vec3, Vec3), u32)>,
}

impl ProbeVolume {
    /// A volume with `settings` (validated by the caller); GPU state is made on the first frame.
    pub(crate) fn new(settings: GiSettings) -> Self {
        Self {
            settings,
            ..Self::default()
        }
    }

    /// Takes new (validated) settings.
    pub(crate) fn configure(&mut self, settings: &GiSettings) {
        self.settings = *settings;
    }

    /// Whether the update traces with hardware ray queries.
    pub(crate) fn ray_queries(&self) -> bool {
        self.probes.as_ref().is_some_and(GiProbes::ray_queries)
    }

    /// The parameter block's bindless index for sampling (after the first `prepare`).
    pub(crate) fn params_index(&self) -> Option<u32> {
        self.probes.as_ref().map(GiProbes::params_index)
    }

    /// This frame's update of the probes over `scene` (settled at once when the lattice resets).
    pub(crate) fn prepare(
        &mut self,
        frame: VolumeFrame<'_>,
        scene: &GiScene,
    ) -> Result<GiPasses, RenderError> {
        if self.probes.is_none() {
            self.probes = Some(GiProbes::new(frame.device, frame.compiler)?);
        }
        self.moved
            .extend(frame.changed.iter().map(|b| (*b, RELOCATE_UPDATES)));
        let mut inputs = self.inputs(frame.world, frame.camera, frame.sky);
        self.age_moved();
        self.frame = self.frame.wrapping_add(1);
        let Some(probes) = self.probes.as_mut() else {
            return Ok(Vec::new());
        };
        if probes.resets_for(&inputs.grid) {
            // The warm-up relocates every probe, so nothing moved is left to relocate.
            self.moved.clear();
            inputs.moved.clear();
            warm_up(probes, frame.device, scene, &inputs)?;
        }
        if !inputs.moved.is_empty() {
            for k in 1..MOVED_UPDATES {
                let extra = GiInputs {
                    frame: inputs
                        .frame
                        .wrapping_add(k.wrapping_mul(EXTRA_FRAME_STRIDE)),
                    ..inputs.clone()
                };
                probes.update(frame.device, scene, &extra)?;
            }
        }
        probes.prepare(frame.device, scene, &inputs)
    }

    /// Counts one update off each moved bound, forgetting those done.
    fn age_moved(&mut self) {
        self.moved.retain_mut(|(_, left)| {
            *left -= 1;
            *left > 0
        });
    }

    /// The update's inputs from the render world and the camera.
    fn inputs(&mut self, world: &RenderWorld, camera: &Mat4, sky: Option<[Vec3; 9]>) -> GiInputs {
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
            sun: GiSun::of(world),
            lights: world.punctual.iter().map(GiLight::from_punctual).collect(),
            sky,
            light_events,
            hysteresis: match self.moved.is_empty() {
                true => super::BASE_HYSTERESIS,
                false => MOVED_HYSTERESIS,
            },
            relocate: false,
            moved: self.moved.iter().map(|(b, _)| *b).collect(),
        }
    }
}

/// A new lattice starts dark: settle it now, so this frame (and a capture) sees converged bounces
/// rather than one.
fn warm_up(
    probes: &mut GiProbes,
    device: &dyn Device,
    scene: &GiScene,
    inputs: &GiInputs,
) -> Result<(), RenderError> {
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
        probes.update(device, scene, &warm)?;
    }
    Ok(())
}

/// The lattice: centred on the settings' centre, else ahead of the camera where its view meets
/// the ground (within half the volume), snapped to the spacing.
fn grid(s: &GiSettings, camera: &Mat4) -> ProbeGrid {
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
