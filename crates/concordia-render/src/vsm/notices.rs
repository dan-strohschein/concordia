//! Shadow losses logged once per renderer (M10 S2): shadowed local lights left unshadowed because
//! `vsm` fell back to CSM, shadowed lights beyond `[render.vsm] max_local_lights`, shadow pages
//! the pool had no room for, and page draws beyond the most the lists grow to. The counts are in `render.stats.shadows` every frame; the log says it once, with the reason.

use concordia_core::id::EntityId;

use crate::extract::PunctualLight;

/// Most lights a fallback log line names; the rest are counted.
pub(crate) const NAMED_LIGHTS: usize = 16;

/// Which shadow losses were logged already.
#[derive(Debug, Default, Clone)]
pub(crate) struct ShadowNotices {
    fallback_logged: bool,
    dropped_logged: bool,
    starved_logged: bool,
    undrawn_logged: bool,
}

impl ShadowNotices {
    /// Logs, the first time it happens, the shadowed local `lights` left unshadowed by the CSM
    /// fallback and its `reason`.
    pub(crate) fn fallback(&mut self, reason: &str, lights: &[EntityId]) {
        if lights.is_empty() || self.fallback_logged {
            return;
        }
        self.fallback_logged = true;
        tracing::warn!(
            target: "concordia::render",
            reason,
            count = lights.len(),
            lights = %named(lights),
            "virtual shadow maps can't run here and CSM shadows only the sun: shadowed spot and point lights render unshadowed under the CSM fallback"
        );
    }

    /// Logs, the first time it happens, that `dropped` shadowed lights were beyond `max` (the
    /// selection's limit).
    pub(crate) fn dropped(&mut self, dropped: usize, max: u8) {
        if dropped == 0 || self.dropped_logged {
            return;
        }
        self.dropped_logged = true;
        tracing::warn!(
            target: "concordia::render",
            dropped,
            max,
            "shadowed spot and point lights beyond max_local_lights render unshadowed ([render.vsm] max_local_lights)"
        );
    }

    /// Logs, the first time it happens, that a pool of `pool` pages had no room for `starved` of
    /// the `requested` shadow pages. True when it logged.
    pub(crate) fn starved(&mut self, starved: u64, requested: u64, pool: u32) -> bool {
        if starved == 0 || self.starved_logged {
            return false;
        }
        self.starved_logged = true;
        tracing::warn!(
            target: "concordia::render",
            starved,
            requested,
            pool_pages = pool,
            "the shadow page pool is full: some shadows are coarser or missing; raise [render.vsm] pool_pages (64 KB each)"
        );
        true
    }

    /// Logs, the first time it happens, that `dropped` casters' page draws didn't fit even the
    /// largest list.
    pub(crate) fn undrawn(&mut self, dropped: u64) {
        if dropped == 0 || self.undrawn_logged {
            return;
        }
        self.undrawn_logged = true;
        tracing::warn!(
            target: "concordia::render",
            dropped,
            "too many shadow casters for the page draw lists: some shadows are missing; raise [render.vsm] pool_pages"
        );
    }
}

/// The lights whose shadows the CSM fallback drops: every spot and point light with shadows.
pub(crate) fn shadowed_local_lights(lights: &[PunctualLight]) -> Vec<EntityId> {
    lights
        .iter()
        .filter(|l| l.shadows.is_some())
        .map(|l| l.entity)
        .collect()
}

/// The first [`NAMED_LIGHTS`] of `lights`, comma-separated, then how many more.
fn named(lights: &[EntityId]) -> String {
    let mut out = lights
        .iter()
        .take(NAMED_LIGHTS)
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(", ");
    if lights.len() > NAMED_LIGHTS {
        out.push_str(&format!(" and {} more", lights.len() - NAMED_LIGHTS));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(n: u64) -> EntityId {
        format!("018bcfe5-6800-7000-a424-{n:012x}").parse().unwrap()
    }

    fn ids(n: u64) -> Vec<EntityId> {
        (1..=n).map(id).collect()
    }

    #[test]
    fn named_lists_the_first_lights_and_counts_the_rest() {
        assert_eq!(named(&ids(2)), format!("{}, {}", ids(2)[0], ids(2)[1]));
        let many = named(&ids(NAMED_LIGHTS as u64 + 3));
        assert!(many.ends_with(" and 3 more"), "{many}");
        assert_eq!(many.matches(", ").count(), NAMED_LIGHTS - 1, "{many}");
    }

    #[test]
    fn a_full_pool_is_logged_once() {
        let mut notices = ShadowNotices::default();
        assert!(!notices.starved(0, 10, 64), "nothing starved");
        assert!(notices.starved(3, 67, 64));
        assert!(!notices.starved(3, 67, 64), "already said");
    }

    #[test]
    fn only_shadowed_lights_are_listed() {
        let light = |entity, shadows| PunctualLight {
            entity,
            position: Default::default(),
            direction: Default::default(),
            kind: crate::extract::PunctualKind::Point,
            color: [1.0; 3],
            intensity_lumens: 1.0,
            range: 1.0,
            shadows,
            source_radius: 0.0,
            falloff_exponent: 2.0,
            scales: Default::default(),
        };
        let [a, b] = [id(1), id(2)];
        let lights = [light(a, Some(Default::default())), light(b, None)];
        assert_eq!(shadowed_local_lights(&lights), vec![a]);
    }
}
