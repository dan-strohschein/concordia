//! One probe volume driven frame by frame (M4 4.8; shared since M9 9.6c): its lattice placed from
//! the camera, warmed up when it resets, light events and relocation after moves. Probe GI runs
//! one over its scene; Photon's radiance cache runs a cascade of them over its proxies.

use std::collections::BTreeMap;

use concordia_core::id::EntityId;
use concordia_core::math::{Mat4, UVec3, Vec3};
use concordia_rhi::Device;
use concordia_shaders::ShaderCompiler;

use super::moved::Moved;
use super::{GiInputs, GiLight, GiPasses, GiProbes, GiScene, GiSettings, GiSun, ProbeGrid};
use crate::{PunctualLight, RenderError, RenderWorld};

/// Updates run at once when the lattice resets (each adds a bounce): the first `WARMUP_FAST` with
/// hysteresis 0.5, then until `WARMUP_SETTLE` with 0.9, then the steady weight, so the round-robin
/// frames after it start from quiet distance moments (noisy ones let light through thin walls).
const WARMUP: u32 = 40;
const WARMUP_FAST: u32 = 20;
const WARMUP_SETTLE: u32 = 32;
/// The steady weight of the old value while catching up with a move (`Moved::catches_up`): light the move lets in (a door opening) builds up bounce by bounce, and at the usual
/// weight the last fifth of it took dozens of frames (M9 9.10a1's dynamics gate).
const MOVED_HYSTERESIS: f32 = 0.5;
/// Updates a frame while catching up with a move (each adds a bounce;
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

/// Brightness a light gains or loses this many times over is a switch, not a flicker.
const SWITCHED: f32 = 2.0;

/// The lights a volume saw last, to notice the ones that come, go or switch.
#[derive(Default)]
struct Lights(BTreeMap<EntityId, Seen>);

/// A light as last reported.
#[derive(Clone, Copy)]
struct Seen {
    at: Vec3,
    range: f32,
    brightness: f32,
}

impl Lights {
    /// Takes this frame's lights; returns where new ones are, and the place and range of each that
    /// came, went or switched on or off.
    fn frame(&mut self, lights: &[PunctualLight]) -> (Vec<Vec3>, Vec<(Vec3, f32)>) {
        let mut before = std::mem::take(&mut self.0);
        let (mut new, mut changed) = (Vec::new(), Vec::new());
        for l in lights {
            let mut now = Seen {
                at: l.position,
                range: l.range,
                brightness: GiLight::from_punctual(l).intensity.max_element(),
            };
            let old = before.remove(&l.entity);
            match old {
                // Slow fades add up: compare with the brightness last reported.
                Some(old) if !old.switched(now.brightness) => now.brightness = old.brightness,
                _ => changed.push((now.at, now.range)),
            }
            if old.is_none() {
                new.push(now.at);
            }
            self.0.insert(l.entity, now);
        }
        let gone = before.values().filter(|s| s.brightness > 0.0);
        changed.extend(gone.map(|s| (s.at, s.range)));
        (new, changed)
    }
}

impl Seen {
    /// Whether `brightness` is another state than the one last reported.
    fn switched(&self, brightness: f32) -> bool {
        let (low, high) = (
            self.brightness.min(brightness),
            self.brightness.max(brightness),
        );
        high > SWITCHED * low
    }
}

/// A probe volume and its per-frame state.
#[derive(Default)]
pub(crate) struct ProbeVolume {
    settings: GiSettings,
    probes: Option<GiProbes>,
    frame: u32,
    /// Last frame's lights.
    lights: Lights,
    /// What moved lately.
    moved: Moved,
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
        let moved = self.moved.frame(&frame.changed, self.settings.turns);
        let mut inputs = GiInputs {
            moved,
            ..self.inputs(frame.world, frame.camera, frame.sky)
        };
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
        if self.moved.catches_up() && !inputs.moved.is_empty() {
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

    /// The update's inputs from the render world and the camera.
    fn inputs(&mut self, world: &RenderWorld, camera: &Mat4, sky: Option<[Vec3; 9]>) -> GiInputs {
        let (light_events, light_changes) = self.lights.frame(&world.punctual);
        GiInputs {
            grid: grid(&self.settings, camera),
            rays: self.settings.rays,
            frame: self.frame,
            sun: GiSun::of(world),
            lights: world.punctual.iter().map(GiLight::from_punctual).collect(),
            sky,
            light_events,
            light_changes,
            hysteresis: match self.moved.catches_up() {
                true => MOVED_HYSTERESIS,
                false => super::BASE_HYSTERESIS,
            },
            relocate: false,
            moved: Vec::new(),
            turns: self.settings.turns,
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

#[cfg(test)]
mod tests {
    use concordia_core::id::{DeterministicIdGen, IdSource};
    use concordia_core::math::Quat;

    use super::*;

    fn lamp(entity: EntityId, intensity_lumens: f32) -> PunctualLight {
        PunctualLight {
            entity,
            position: Vec3::Y,
            direction: Quat::IDENTITY * Vec3::NEG_Z,
            kind: crate::PunctualKind::Point,
            color: [1.0; 3],
            intensity_lumens,
            range: 9.0,
            shadows: None,
            source_radius: 0.0,
            falloff_exponent: 2.0,
            scales: Default::default(),
        }
    }

    /// Lights that come, go, switch or fade are reported once, over their range; a flicker isn't.
    #[test]
    fn switched_lights_are_noticed() {
        let id = DeterministicIdGen::new(3).next_id().unwrap();
        let mut lights = Lights::default();
        let changed = vec![(Vec3::Y, 9.0)];
        let mut frame = |lumens: Option<f32>| {
            let now: Vec<_> = lumens.map(|l| lamp(id, l)).into_iter().collect();
            lights.frame(&now)
        };
        assert_eq!(frame(Some(0.0)), (vec![Vec3::Y], changed.clone()), "new");
        assert_eq!(frame(Some(0.0)), (vec![], vec![]), "unlit still");
        assert_eq!(frame(Some(2400.0)), (vec![], changed.clone()), "lit");
        assert_eq!(frame(Some(1500.0)), (vec![], vec![]), "a flicker");
        assert_eq!(
            frame(Some(1100.0)),
            (vec![], changed.clone()),
            "a slow fade"
        );
        assert_eq!(frame(Some(0.0)), (vec![], changed.clone()), "burned out");
        assert_eq!(frame(Some(2400.0)).1, changed, "lit again");
        assert_eq!(frame(None), (vec![], changed), "gone");
        assert_eq!(frame(None), (vec![], vec![]), "still gone");
    }
}
