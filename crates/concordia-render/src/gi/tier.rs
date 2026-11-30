//! GI's quality tiers (`[render] gi_tier`, `render.set_gi` `tier`; M9 9.9b): which technique and
//! tracing a GI setting runs, from what was asked and what the device can do.

use concordia_reflect::Reflect;
use concordia_rhi::RhiCaps;
use serde::{Deserialize, Serialize};

use super::{Gi, GiTechnique};

/// GI's quality, cheapest first.
#[allow(non_camel_case_types)]
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, Reflect,
)]
pub enum GiTier {
    /// DDGI-style probes (probe GI).
    low,
    /// Photon traced through the distance field; reflections from the environment probe.
    medium,
    /// Photon traced with hardware ray queries where accelerated, with traced reflections.
    high,
    /// Hardware tracing with full hit shading (not built yet: runs as `high`).
    epic,
}

impl GiTier {
    /// The tier a device runs Photon at by default: `high` with hardware ray tracing, `medium`
    /// where Photon runs, else `low`.
    pub fn default_for(caps: &RhiCaps) -> Self {
        match (photon_supported(caps), hardware_tracing(caps)) {
            (Err(_), _) => Self::low,
            (Ok(()), true) => Self::high,
            (Ok(()), false) => Self::medium,
        }
    }

    /// What runs of this tier on `caps`, and why it fell back (`None`: as asked).
    pub fn on(self, caps: &RhiCaps) -> (Self, Option<String>) {
        let mut why = Vec::new();
        let mut tier = self;
        if tier == Self::epic {
            why.push("hit shading isn't built yet (epic runs as high)".to_owned());
            tier = Self::high;
        }
        if tier == Self::high && !hardware_tracing(caps) {
            why.push("no hardware ray tracing (high runs as medium)".to_owned());
            tier = Self::medium;
        }
        if let (Self::medium, Err(reason)) = (tier, photon_supported(caps)) {
            why.push(format!("Photon can't run: {reason} (medium runs as low)"));
            tier = Self::low;
        }
        (tier, (!why.is_empty()).then(|| why.join("; ")))
    }
}

/// Whether the device traces rays in hardware (Photon's hardware tracer, `gi::photon::tracer`).
fn hardware_tracing(caps: &RhiCaps) -> bool {
    caps.ray_tracing && caps.hw_ray_tracing
}

/// Why Photon can't run on `caps`, if it can't.
pub fn photon_supported(caps: &RhiCaps) -> Result<(), &'static str> {
    if !caps.bindless {
        return Err("no bindless resources");
    }
    if caps.max_texture_3d == 0 {
        return Err("no 3D textures");
    }
    Ok(())
}

/// The GI a setting runs on a device: the technique, its tier, and what was asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Resolved {
    /// The technique that runs (`off`: none).
    pub technique: GiTechnique,
    /// The tier it runs at (`None` while off).
    pub tier: Option<GiTier>,
    /// The tier asked for (`None`: the device's default).
    pub requested: Option<GiTier>,
    /// Why the tier differs from the one asked for (or the default), if it does.
    pub reason: Option<String>,
}

impl Gi {
    /// The technique and tier this setting runs on `caps`: `photon` runs as `probes` (the low
    /// tier) where the device can't run Photon (M9 9.10, P8).
    pub fn runs_on(&self, caps: &RhiCaps) -> (GiTechnique, Option<GiTier>) {
        let resolved = resolve(self.technique, self.tier, caps);
        (resolved.technique, resolved.tier)
    }
}

/// What `technique` at `tier` (or the device's default) runs on `caps`.
pub(crate) fn resolve(technique: GiTechnique, tier: Option<GiTier>, caps: &RhiCaps) -> Resolved {
    let resolved = |technique, ran, reason| Resolved {
        technique,
        tier: ran,
        requested: tier,
        reason,
    };
    match technique {
        GiTechnique::off => resolved(GiTechnique::off, None, None),
        GiTechnique::probes => {
            let reason = tier
                .filter(|t| *t != GiTier::low)
                .map(|t| format!("probes are the low tier ({t:?} asked)"));
            resolved(GiTechnique::probes, Some(GiTier::low), reason)
        }
        GiTechnique::photon => {
            let (ran, reason) = tier.unwrap_or_else(|| GiTier::default_for(caps)).on(caps);
            // The default is low only where Photon can't run: say so, as a fallback from medium.
            let reason = reason.or_else(|| match (tier, photon_supported(caps)) {
                (None, Err(why)) => Some(format!("Photon can't run: {why} (probes run)")),
                _ => None,
            });
            let runs = match ran {
                GiTier::low => GiTechnique::probes,
                _ => GiTechnique::photon,
            };
            resolved(runs, Some(ran), reason)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn caps(ray_tracing: bool, hw: bool) -> RhiCaps {
        RhiCaps {
            ray_tracing,
            hw_ray_tracing: hw,
            max_texture_3d: 2048,
            ..crate::test_gpu::caps()
        }
    }

    #[test]
    fn gi_tier_default_follows_the_caps() {
        assert_eq!(GiTier::default_for(&caps(true, true)), GiTier::high);
        assert_eq!(
            GiTier::default_for(&caps(true, false)),
            GiTier::medium,
            "ray queries in software lose to the distance field"
        );
        assert_eq!(GiTier::default_for(&caps(false, false)), GiTier::medium);
        let no_3d = RhiCaps {
            max_texture_3d: 0,
            ..caps(true, true)
        };
        assert_eq!(GiTier::default_for(&no_3d), GiTier::low, "Photon can't run");
    }

    #[test]
    fn a_tier_the_device_cannot_run_falls_back_and_says_why() {
        assert_eq!(GiTier::high.on(&caps(true, true)), (GiTier::high, None));
        let (ran, why) = GiTier::high.on(&caps(true, false));
        assert_eq!(ran, GiTier::medium);
        assert!(why.unwrap().contains("hardware ray tracing"));
        let (ran, why) = GiTier::epic.on(&caps(true, true));
        assert_eq!(ran, GiTier::high, "hit shading isn't built: epic runs high");
        assert!(why.unwrap().contains("hit shading"));
        let (ran, why) = GiTier::epic.on(&caps(false, false));
        assert_eq!(ran, GiTier::medium);
        let why = why.unwrap();
        assert!(why.contains("hit shading") && why.contains("hardware ray tracing"));
        let no_3d = RhiCaps {
            max_texture_3d: 0,
            ..caps(true, true)
        };
        let (ran, why) = GiTier::medium.on(&no_3d);
        assert_eq!(ran, GiTier::low);
        assert!(why.unwrap().contains("3D textures"));
        assert_eq!(GiTier::low.on(&no_3d), (GiTier::low, None));
    }

    /// M9 9.10a2: Photon at the device's default tier on a device that can't run it runs probe GI
    /// and says why (the fallback a new project takes there, P8).
    #[test]
    fn photon_by_default_where_it_cannot_run_says_why() {
        let no_3d = RhiCaps {
            max_texture_3d: 0,
            ..caps(true, true)
        };
        let ran = resolve(GiTechnique::photon, None, &no_3d);
        assert_eq!(
            (ran.technique, ran.tier, ran.requested),
            (GiTechnique::probes, Some(GiTier::low), None)
        );
        assert!(ran.reason.unwrap().contains("3D textures"));
        assert_eq!(
            resolve(GiTechnique::photon, None, &caps(true, true)).reason,
            None
        );
    }

    #[test]
    fn each_setting_resolves_to_a_technique_and_tier() {
        let hw = caps(true, true);
        let off = resolve(GiTechnique::off, Some(GiTier::high), &hw);
        assert_eq!((off.technique, off.tier), (GiTechnique::off, None));
        let probes = resolve(GiTechnique::probes, None, &hw);
        assert_eq!(
            (probes.technique, probes.tier),
            (GiTechnique::probes, Some(GiTier::low))
        );
        let asked_high = resolve(GiTechnique::probes, Some(GiTier::high), &hw);
        assert_eq!(
            asked_high.tier,
            Some(GiTier::low),
            "probes are the low tier"
        );
        assert_eq!(asked_high.requested, Some(GiTier::high));
        assert!(asked_high.reason.unwrap().contains("probes"));
        let default = resolve(GiTechnique::photon, None, &hw);
        assert_eq!(
            (default.technique, default.tier, default.requested),
            (GiTechnique::photon, Some(GiTier::high), None)
        );
        let low = resolve(GiTechnique::photon, Some(GiTier::low), &hw);
        assert_eq!(
            (low.technique, low.tier),
            (GiTechnique::probes, Some(GiTier::low)),
            "Photon's low tier is the probes"
        );
        let medium = resolve(GiTechnique::photon, Some(GiTier::medium), &hw);
        assert_eq!(
            (medium.technique, medium.tier, medium.reason),
            (GiTechnique::photon, Some(GiTier::medium), None)
        );
        let fallback = resolve(GiTechnique::photon, Some(GiTier::high), &caps(true, false));
        assert_eq!(fallback.tier, Some(GiTier::medium));
        assert!(fallback.reason.is_some());
    }

    #[test]
    fn tier_names_parse_and_bad_ones_are_refused() {
        let all: Vec<GiTier> =
            serde_json::from_str(r#"["low", "medium", "high", "epic"]"#).unwrap();
        assert_eq!(
            all,
            [GiTier::low, GiTier::medium, GiTier::high, GiTier::epic]
        );
        let err = serde_json::from_str::<GiTier>(r#""ultra""#).unwrap_err();
        assert!(err.to_string().contains("ultra"), "{err}");
    }
}
