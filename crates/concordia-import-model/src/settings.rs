//! Model import settings (the sidecar's `settings`), shared by the glTF, FBX and OBJ importers:
//! clip events by clip name (M2 phase 2.4.4), meshlets (M4 4.2), UV generation (M15 15.2b) and
//! the clips' sample rate (M21 21.102).

use std::collections::BTreeMap;

use concordia_assets::{ClipData, ClipEvent, NotifyLayout, validate_events};
use serde::Deserialize;

use crate::uvs::{Uv1Mode, UvResolution, UvSettings, UvsMode};

/// A model file's import settings.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelSettings {
    /// Events to add to each clip, by clip name (seconds from the clip's start).
    #[serde(default)]
    pub clip_events: BTreeMap<String, Vec<ClipEvent>>,
    /// The editor's notify tracks for each clip's events, by clip name (cosmetic; ADR-0421).
    #[serde(default)]
    pub clip_notify_tracks: BTreeMap<String, NotifyLayout>,
    /// The exposure (EV100) at which the file's emission looks right: imported emission is screen
    /// brightness at this exposure, converted to nits (ADR-0102). Null: the project's default.
    #[serde(default)]
    pub emissive_reference_ev100: Option<f32>,
    /// Which static meshes get meshlets (`"auto"`, `true` or `false`; M4 4.2).
    #[serde(default)]
    pub meshlets: crate::MeshletMode,
    /// Build levels of detail for meshes without meshlets (M21 21.89, ADR-0525; off by default).
    #[serde(default)]
    pub lods: bool,
    /// What to do with `uv0`: `"keep"`, `"generate_if_missing"` or `"regenerate"` (M15 15.2b).
    #[serde(default)]
    pub uvs: UvsMode,
    /// What to do with `uv1`: `"keep"` or `"generate"` (M15 15.2b).
    #[serde(default)]
    pub uv1: Uv1Mode,
    /// The atlas resolution generated UVs are padded for (16..=16384, default 1024).
    #[serde(default)]
    pub uv_resolution: UvResolution,
    /// Bake every clip at this many keys a second (0 < rate ≤ 1000), from 0 through the clip's
    /// end (Unreal's "Custom Sample Rate"; M21 21.102). None: the file's own keys.
    #[serde(default)]
    pub sample_rate: Option<f64>,
}

/// The highest `sample_rate`.
const MAX_SAMPLE_RATE: f64 = 1000.0;

/// Fails unless `rate` is a usable `sample_rate` (finite, above 0, at most 1000 keys a second).
pub fn check_sample_rate(rate: f64) -> Result<(), String> {
    match rate.is_finite() && rate > 0.0 && rate <= MAX_SAMPLE_RATE {
        true => Ok(()),
        false => Err(format!(
            "sample_rate {rate} is outside 0 (exclusive) to {MAX_SAMPLE_RATE}"
        )),
    }
}

impl ModelSettings {
    /// Reads settings from the sidecar's JSON; unknown keys are errors.
    pub fn from_json(json: &serde_json::Value) -> Result<Self, String> {
        let settings = Self::deserialize(json).map_err(|e| format!("import settings: {e}"))?;
        match settings.emissive_reference_ev100 {
            Some(ev) if !(-10.0..=30.0).contains(&ev) => Err(format!(
                "import settings: emissive_reference_ev100 {ev} is outside -10..=30"
            )),
            _ => match settings.sample_rate.map(check_sample_rate) {
                Some(Err(e)) => Err(format!("import settings: {e}")),
                _ => Ok(settings),
            },
        }
    }

    /// The settings every model importer declares (null: filled from the project's defaults).
    /// The UV keys are left out, so sidecars and import keys stay as they were (ADR-0321).
    pub fn defaults() -> serde_json::Value {
        serde_json::json!({ "emissive_reference_ev100": null, "meshlets": "auto" })
    }

    /// The UV generation settings.
    pub fn uv_settings(&self) -> UvSettings {
        UvSettings {
            uvs: self.uvs,
            uv1: self.uv1,
            resolution: self.uv_resolution.get(),
        }
    }

    /// Nits per unit of imported emission: 1.2 · 2^EV at the reference exposure (EV 0 when unset).
    pub fn emission_scale(&self) -> f32 {
        1.2 * 2f32.powf(self.emissive_reference_ev100.unwrap_or(0.0))
    }

    /// Bakes `clip` at the sample rate, if any, and gives it its events (sorted by time, ties in
    /// authored order) and validates them.
    pub fn apply(&self, clip: &mut ClipData) -> Result<(), String> {
        if let Some(rate) = self.sample_rate {
            concordia_anim::bake_clip(clip, rate);
        }
        let Some(events) = self.clip_events.get(&clip.name) else {
            return Ok(());
        };
        clip.events.clone_from(events);
        clip.events.sort_by(|a, b| a.time.total_cmp(&b.time));
        validate_events(clip).map_err(|e| format!("clip_events {:?}: {e}", clip.name))
    }

    /// Fails when an event names a clip the file doesn't have (`clips` are the file's names).
    pub fn check_clips<'a>(&self, clips: impl IntoIterator<Item = &'a str>) -> Result<(), String> {
        let clips: Vec<&str> = clips.into_iter().collect();
        let unknown = |field: &'static str, keys: Vec<&String>| {
            keys.into_iter()
                .find(|k| !clips.contains(&k.as_str()))
                .map(|k| (field, k.clone()))
        };
        let found = unknown("clip_events", self.clip_events.keys().collect()).or_else(|| {
            unknown(
                "clip_notify_tracks",
                self.clip_notify_tracks.keys().collect(),
            )
        });
        match found {
            Some((field, clip)) => Err(format!(
                "{field} names {clip:?}, which this file doesn't have; its clips are {clips:?}"
            )),
            None => Ok(()),
        }
    }
}
