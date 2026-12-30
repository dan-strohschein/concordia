//! Whether the world held still (M10 10.5 follow-up): still rejection runs only for a history's
//! turnover after something that changes lighting changed, so a still pose keeps its convergence.

use crate::extract::{LightView, PunctualLight, RenderWorld, SkinView};
use crate::light_switch::Lights;
use crate::{Environment, Fog};

/// The parts of a frame's world that light surfaces without moving them.
#[derive(Debug, PartialEq)]
struct Lighting {
    lights: Vec<LightView>,
    punctual: Vec<PunctualLight>,
    pieces: Vec<SkinView>,
    environment: Option<Environment>,
    fog: Option<Fog>,
}

/// Frames after a light switches in which depth edges drop its old light too. Any longer and
/// sub-pixel wires would shimmer for longer.
const RELIT_FRAMES: u32 = 2;

/// What changed lighting last frame could compare, and the frames since anything did.
#[derive(Debug)]
pub(crate) struct Stillness {
    /// Last frame's lighting (`None`: no frame since the start or a reset).
    last: Option<Lighting>,
    /// Frames since the last change (`u32::MAX`: none seen).
    still: u32,
    /// Last frame's lamps.
    lamps: Lights,
    /// Frames since a lamp came, went or switched (`u32::MAX`: none seen).
    since_switch: u32,
}

impl Default for Stillness {
    fn default() -> Self {
        Self {
            last: None,
            still: u32::MAX,
            lamps: Lights::default(),
            since_switch: u32::MAX,
        }
    }
}

/// Whether `world` animates on its own this frame: a garment moved since last frame (`draped`,
/// from `MotionHistory::advance_garments`; one at rest keeps its convergence) or effects playing.
pub(crate) fn animated(world: &RenderWorld, draped: bool) -> bool {
    draped || !world.effects.is_empty()
}

impl Stillness {
    /// Records a frame of `world`: it changed if `moved` (a drawn world, a palette or the camera,
    /// from `MotionHistory::advance`), `animated` (a garment moved or effects playing), or a
    /// light, rigid piece, the environment or the fog differs from last frame's.
    pub(crate) fn observe(&mut self, world: &RenderWorld, moved: bool, animated: bool) {
        let now = Lighting {
            lights: world.lights.clone(),
            punctual: world.punctual.clone(),
            pieces: world.pieces.clone(),
            environment: world.environment.clone(),
            fog: world.fog.clone(),
        };
        let relit = self.last.as_ref().is_some_and(|last| *last != now);
        let changed = moved || animated || relit;
        self.still = if changed {
            0
        } else {
            self.still.saturating_add(1)
        };
        let switched = !self.lamps.frame(&world.punctual).1.is_empty();
        self.since_switch = match switched && self.last.is_some() {
            true => 0,
            false => self.since_switch.saturating_add(1),
        };
        self.last = Some(now);
    }

    /// Whether still rejection runs: something changed within the last `phases` frames (a
    /// history's turnover).
    pub(crate) fn rejecting(&self, phases: f32) -> bool {
        debug_assert!(phases >= 1.0, "phases {phases}");
        (self.still as f32) < phases
    }

    /// Whether a lamp just switched: its old light must go from depth edges too, which still
    /// rejection otherwise leaves alone.
    pub(crate) fn relit(&self) -> bool {
        self.since_switch < RELIT_FRAMES
    }

    /// Forgets last frame (camera cuts, scene loads): the next frame changes nothing.
    pub(crate) fn reset(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use concordia_core::math::Vec3;

    fn sun(lux: f32) -> RenderWorld {
        use concordia_core::id::{DeterministicIdGen, IdSource};
        let entity = DeterministicIdGen::new(3).next_id().unwrap();
        RenderWorld {
            lights: vec![LightView {
                entity,
                direction: Vec3::new(0.0, -1.0, 0.0),
                light: crate::DirectionalLight {
                    illuminance_lux: lux,
                    ..Default::default()
                },
            }],
            ..Default::default()
        }
    }

    #[test]
    fn a_still_world_stops_rejecting_after_a_turnover() {
        let mut s = Stillness::default();
        assert!(!s.rejecting(8.0), "nothing changed yet");
        s.observe(&sun(1.0), false, false);
        assert!(!s.rejecting(8.0), "the first frame changes nothing");
        s.observe(&sun(1.0), true, false);
        for k in 0..8 {
            assert!(s.rejecting(8.0), "{k} frames after a move");
            s.observe(&sun(1.0), false, false);
        }
        assert!(!s.rejecting(8.0), "8 still frames later");
    }

    #[test]
    fn lights_and_animation_count_as_changes() {
        let mut s = Stillness::default();
        s.observe(&sun(1.0), false, false);
        s.observe(&sun(2.0), false, false);
        assert!(s.rejecting(1.0), "the sun changed");
        s.observe(&sun(2.0), false, false);
        assert!(!s.rejecting(1.0));
        s.observe(&sun(2.0), false, true);
        assert!(s.rejecting(1.0), "animated");
        s.observe(&sun(2.0), false, false);
        s.reset();
        s.observe(&sun(5.0), false, false);
        assert!(!s.rejecting(1.0), "after a reset");
    }

    #[test]
    fn punctual_lights_and_rigid_pieces_count_as_changes() {
        use concordia_core::id::{DeterministicIdGen, IdSource};
        let mut ids = DeterministicIdGen::new(5);
        let (lamp, piece) = (ids.next_id().unwrap(), ids.next_id().unwrap());
        let world = |lumens: f32, x: f32| RenderWorld {
            punctual: vec![PunctualLight {
                entity: lamp,
                position: Vec3::Y,
                direction: Vec3::NEG_Y,
                kind: crate::extract::PunctualKind::Point,
                color: [1.0; 3],
                intensity_lumens: lumens,
                range: 10.0,
                shadows: None,
                source_radius: 0.0,
                falloff_exponent: 2.0,
                scales: Default::default(),
            }],
            pieces: vec![SkinView {
                entity: piece,
                world: concordia_core::math::Mat4::IDENTITY,
                palette: vec![concordia_core::math::Mat4::from_translation(Vec3::X * x)],
                joints: Vec::new(),
                skeleton: None,
            }],
            ..sun(1.0)
        };
        let mut s = Stillness::default();
        s.observe(&world(100.0, 0.0), false, false);
        s.observe(&world(100.0, 0.0), false, false);
        assert!(!s.rejecting(1.0), "still");
        assert!(!s.relit(), "no lamp switched");
        s.observe(&world(400.0, 0.0), false, false);
        assert!(s.rejecting(1.0), "a lamp brightened");
        assert!(s.relit(), "a lamp switched");
        s.observe(&world(400.0, 0.0), false, false);
        assert!(!s.rejecting(1.0), "still");
        s.observe(&world(400.0, 1.0), false, false);
        assert!(s.rejecting(1.0), "a rigid piece moved");
        for _ in 0..RELIT_FRAMES {
            s.observe(&world(300.0, 1.0), false, false);
        }
        assert!(!s.relit(), "a flicker isn't a switch");
    }

    #[test]
    fn a_reset_forgets_a_recent_change() {
        let mut s = Stillness::default();
        s.observe(&sun(1.0), false, false);
        s.observe(&sun(1.0), true, false);
        assert!(s.rejecting(8.0), "just moved");
        s.reset();
        assert!(!s.rejecting(8.0), "a camera cut: nothing changed since");
        s.observe(&sun(1.0), false, false);
        assert!(!s.rejecting(8.0), "the first frame after it");
    }

    #[test]
    fn garments_and_effects_animate() {
        let still = RenderWorld::default();
        assert!(!animated(&still, false), "nothing moved");
        assert!(animated(&still, true), "a garment moved");
        use concordia_core::id::{DeterministicIdGen, IdSource};
        let effect = concordia_sparx::engine::EffectInstance {
            entity: DeterministicIdGen::new(9).next_id().unwrap(),
            world: concordia_core::math::Mat4::IDENTITY,
            effect: "asset:0193a1c2-7e40-7000-8000-0000000051e8"
                .parse()
                .unwrap(),
            playing: true,
            params: Default::default(),
            bound: Default::default(),
            entities: Default::default(),
            seed: None,
            cull: Default::default(),
            runtime: Default::default(),
            prewarm: true,
        };
        let sparkling = RenderWorld {
            effects: vec![effect],
            ..Default::default()
        };
        assert!(animated(&sparkling, false), "an effect playing");
    }

    #[test]
    fn the_environment_and_fog_count_as_changes() {
        let mut s = Stillness::default();
        let fogged = |density: f32| RenderWorld {
            fog: Some(crate::Fog {
                density,
                ..Default::default()
            }),
            ..sun(1.0)
        };
        s.observe(&fogged(0.02), false, false);
        s.observe(&fogged(0.02), false, false);
        assert!(!s.rejecting(1.0), "still");
        s.observe(&fogged(0.1), false, false);
        assert!(s.rejecting(1.0), "the fog thickened");
        s.observe(&fogged(0.1), false, false);
        let lit = |intensity: f32| RenderWorld {
            environment: Some(crate::Environment {
                map: "asset:0193a1c2-7e40-7000-8000-0000000051e7"
                    .parse()
                    .unwrap(),
                intensity,
                skybox: false,
                material: None,
                background: None,
                ambient: Default::default(),
            }),
            ..fogged(0.1)
        };
        s.observe(&lit(1.0), false, false);
        assert!(s.rejecting(1.0), "an environment appeared");
        s.observe(&lit(1.0), false, false);
        assert!(!s.rejecting(1.0), "still");
        s.observe(&lit(4.0), false, false);
        assert!(s.rejecting(1.0), "the sky brightened");
    }
}
