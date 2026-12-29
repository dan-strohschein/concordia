//! Which lights came, went or switched on or off since last frame (M19): probe GI follows them, and
//! the temporal resolve drops their old light.

use std::collections::BTreeMap;

use concordia_core::id::EntityId;
use concordia_core::math::Vec3;

use crate::PunctualLight;
use crate::gi::GiLight;

/// Brightness a light gains or loses this many times over is a switch, not a flicker.
const SWITCHED: f32 = 2.0;

/// The lights seen last, to notice the ones that come, go or switch.
#[derive(Debug, Default)]
pub(crate) struct Lights(BTreeMap<EntityId, Seen>);

/// A light as last reported.
#[derive(Clone, Copy, Debug)]
struct Seen {
    at: Vec3,
    range: f32,
    brightness: f32,
}

impl Lights {
    /// Takes this frame's lights; returns where new ones are, and the place and range of each that
    /// came, went or switched on or off.
    pub(crate) fn frame(&mut self, lights: &[PunctualLight]) -> (Vec<Vec3>, Vec<(Vec3, f32)>) {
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
