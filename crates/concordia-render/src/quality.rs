//! The player's overall quality (`UserSettings.quality`; Unreal's scalability levels): a ceiling
//! on what the project asks for, so a level only ever makes frames cheaper.

use crate::gi::{Gi, GiTechnique, GiTier};
use crate::temporal::ResolutionScale;

/// Frames the low level's light probes share an update over (a quarter of the work a frame, for
/// light that follows changes more slowly), and the most rays each traces.
const LOW_PROBE_TURNS: u32 = 4;
const LOW_PROBE_RAYS: u32 = 128;

/// A quality level: 0 low, 1 medium, 2 high, 3 epic (the default), 4 cinematic.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Quality(u8);

/// A quality level above 4.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("quality must be 0 to 4, not {0}")]
pub struct QualityError(pub u8);

impl Default for Quality {
    fn default() -> Self {
        Self(3)
    }
}

impl Quality {
    /// A level of 0 to 4.
    pub fn new(level: u8) -> Result<Self, QualityError> {
        match level <= 4 {
            true => Ok(Self(level)),
            false => Err(QualityError(level)),
        }
    }

    /// The level.
    pub fn level(self) -> u8 {
        self.0
    }

    /// The best GI tier the level allows (`None`: any).
    fn gi_ceiling(self) -> Option<GiTier> {
        match self.0 {
            0 => Some(GiTier::low),
            1 => Some(GiTier::medium),
            2 => Some(GiTier::high),
            _ => None,
        }
    }

    /// `gi` at no more than the level's tier, its probes taking turns at the low level.
    pub(crate) fn limit_gi(self, mut gi: Gi) -> Gi {
        if self.0 == 0 {
            gi.settings.turns = gi.settings.turns.max(LOW_PROBE_TURNS);
            gi.settings.rays = gi.settings.rays.min(LOW_PROBE_RAYS);
        }
        let Some(ceiling) = self
            .gi_ceiling()
            .filter(|_| gi.technique == GiTechnique::photon)
        else {
            return gi;
        };
        Gi {
            tier: Some(gi.tier.map_or(ceiling, |t| t.min(ceiling))),
            ..gi
        }
    }

    /// The scale the scene renders at on a display of `density` physical pixels per logical one:
    /// the player's own `scale`, and at low and medium no finer than logical pixels.
    pub(crate) fn limit_scale(self, scale: ResolutionScale, density: f32) -> ResolutionScale {
        match self.0 <= 1 && density > 1.0 {
            true => scale.divided(density),
            false => scale,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn photon(tier: Option<GiTier>) -> Gi {
        Gi {
            technique: GiTechnique::photon,
            tier,
            ..Gi::default()
        }
    }

    /// Levels lower a project's GI tier and never raise it; the default leaves it alone.
    #[test]
    fn quality_only_lowers_the_gi_tier() {
        let tier = |level, asked| Quality::new(level).unwrap().limit_gi(photon(asked)).tier;
        assert_eq!(tier(0, None), Some(GiTier::low));
        assert_eq!(tier(0, Some(GiTier::epic)), Some(GiTier::low));
        assert_eq!(tier(1, Some(GiTier::high)), Some(GiTier::medium));
        assert_eq!(tier(2, Some(GiTier::low)), Some(GiTier::low));
        for asked in [None, Some(GiTier::epic), Some(GiTier::low)] {
            assert_eq!(tier(3, asked), asked);
            assert_eq!(tier(4, asked), asked);
        }
        let off = Gi {
            technique: GiTechnique::off,
            ..Gi::default()
        };
        let limited = Quality(0).limit_gi(off);
        assert_eq!((limited.technique, limited.tier), (off.technique, None));
    }

    /// Only low quality's probes take turns and trace fewer rays, and never cost more than the
    /// project's own.
    #[test]
    fn low_quality_probes_take_turns() {
        let rays = |level, own| {
            let mut gi = photon(None);
            gi.settings.rays = own;
            Quality(level).limit_gi(gi).settings.rays
        };
        assert_eq!((rays(0, 256), rays(0, 32), rays(1, 256)), (128, 32, 256));
        let turns = |level, own| {
            let mut gi = photon(None);
            gi.settings.turns = own;
            Quality(level).limit_gi(gi).settings.turns
        };
        assert_eq!((turns(0, 1), turns(0, 8)), (4, 8));
        assert_eq!((turns(1, 1), turns(3, 1)), (1, 1));
    }

    /// Low and medium draw a dense display's logical pixels, times the player's own scale.
    #[test]
    fn low_quality_draws_logical_pixels() {
        let scale = |level, own, density| {
            let own = ResolutionScale::new(own).unwrap();
            Quality::new(level).unwrap().limit_scale(own, density).get()
        };
        assert_eq!(scale(0, 1.0, 2.0), 0.5);
        assert_eq!(scale(1, 0.75, 2.0), 0.375);
        assert_eq!(scale(0, 0.25, 8.0), 0.25, "never under the least scale");
        assert_eq!(scale(0, 1.0, 1.0), 1.0);
        assert_eq!(scale(2, 1.0, 2.0), 1.0);
        assert_eq!(scale(3, 1.0, 2.0), 1.0);
    }

    #[test]
    fn a_level_above_cinematic_is_refused() {
        assert_eq!(Quality::new(5), Err(QualityError(5)));
        assert_eq!(Quality::default().level(), 3);
    }
}
