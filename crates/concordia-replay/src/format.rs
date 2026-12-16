//! The `.replay.ron` format, version 2: a header, input changes per tick, external outputs
//! (recorded LLM answers, M4 4.12d), checkpoints and every tick's world hash (ADR-0072; M3 phase
//! 3.1a). Version 0 and 1 files are read and migrated.

use std::collections::BTreeMap;

use concordia_api::Fingerprint;
use concordia_input::{ActionState, InputEvent, TextInput};
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::error::ReplayError;

/// The format version this crate writes (it also reads versions 0 and 1).
pub const FORMAT_VERSION: u32 = 2;

/// Version 1 (M3 3.1a): version 2 without `external`.
pub const VERSION_1: u32 = 1;

/// Hex digits kept of each tick's world hash in [`Replay::hashes`].
pub const TICK_HASH_HEX: usize = 16;

/// Ticks per line of [`Replay::hashes`].
pub const TICKS_PER_LINE: usize = 64;

/// A recorded play session (`.replay.ron`, version 2).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct Replay {
    /// Format version (2).
    pub version: u32,
    /// What the session ran on.
    pub header: ReplayHeader,
    /// Ticks recorded.
    pub ticks: u64,
    /// The ticks where some action's state changed, with those actions' new states.
    pub inputs: Vec<InputChange>,
    /// Outputs from outside the simulation applied on each tick (LLM answers), in tick order;
    /// a run feeds them back instead of asking (D8). Omitted when none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub external: Vec<ExternalOutput>,
    /// World hashes at tick 0, every `checkpoint_every` ticks and the last tick.
    pub checkpoints: Vec<Checkpoint>,
    /// Every tick's world hash after it ran (ticks 1..=`ticks`), the first 16 hex digits each,
    /// 64 ticks per line; empty in files migrated from version 0.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hashes: Vec<String>,
}

impl Replay {
    /// Tick `tick`'s world hash prefix (ticks 1..=`ticks`; none without per-tick hashes).
    pub fn tick_hash(&self, tick: u64) -> Option<&str> {
        if tick == 0 || tick > self.ticks {
            return None;
        }
        let index = usize::try_from(tick - 1).ok()?;
        let line = self.hashes.get(index / TICKS_PER_LINE)?;
        let at = (index % TICKS_PER_LINE) * TICK_HASH_HEX;
        line.get(at..at + TICK_HASH_HEX)
    }

    /// The first `ticks` ticks: inputs before them, outputs and checkpoints within them, and
    /// their per-tick hashes (a run of it stops at `ticks`).
    pub fn prefix(&self, ticks: u64) -> Result<Replay, ReplayError> {
        if ticks == 0 || ticks > self.ticks {
            return Err(ReplayError::Prefix {
                ticks,
                recorded: self.ticks,
            });
        }
        let hashes = self.prefix_hashes(ticks)?;
        Ok(Replay {
            ticks,
            inputs: self
                .inputs
                .iter()
                .filter(|i| i.tick < ticks)
                .cloned()
                .collect(),
            external: self
                .external
                .iter()
                .filter(|e| e.tick <= ticks)
                .cloned()
                .collect(),
            checkpoints: self
                .checkpoints
                .iter()
                .filter(|c| c.tick <= ticks)
                .cloned()
                .collect(),
            hashes,
            ..self.clone()
        })
    }

    /// The per-tick hash lines of the first `ticks` ticks (none when the replay has none).
    fn prefix_hashes(&self, ticks: u64) -> Result<Vec<String>, ReplayError> {
        if self.hashes.is_empty() {
            return Ok(Vec::new());
        }
        let all: String = self.hashes.concat();
        let digits = usize::try_from(ticks)
            .ok()
            .and_then(|t| t.checked_mul(TICK_HASH_HEX))
            .filter(|&d| d <= all.len())
            .ok_or_else(|| ReplayError::TickHashes {
                line: self.hashes.len() - 1,
                reason: format!("{} hex digits can't cover a {ticks}-tick prefix", all.len()),
            })?;
        let kept = all.get(..digits).ok_or_else(|| ReplayError::TickHashes {
            line: 0,
            reason: "a hash line is not ASCII".into(),
        })?;
        Ok(kept
            .as_bytes()
            .chunks(TICKS_PER_LINE * TICK_HASH_HEX)
            .map(|line| String::from_utf8_lossy(line).into_owned())
            .collect())
    }
}

/// What a replay was recorded with; a run refuses a different engine, scene, seed or code.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct ReplayHeader {
    /// Engine version.
    pub engine: String,
    /// OS and CPU, e.g. `macos-aarch64` (replays are exact on one platform; none: migrated).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub platform: Option<String>,
    /// BLAKE3 of `concordia.toml` (of nothing when absent; none: migrated).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manifest_hash: Option<String>,
    /// Project-relative scene path.
    pub scene: String,
    /// The scene's edit-world hash when recording started.
    pub scene_hash: String,
    /// Play-world RNG seed (`[sim] seed`).
    pub seed: u64,
    /// Fixed tick rate.
    pub rate_hz: u32,
    /// Job threads of the recording engine (for information; runs may use any count).
    pub threads: u32,
    /// Ticks between checkpoints.
    pub checkpoint_every: u32,
    /// The code and content the engine ran: module fingerprints (e.g. script builds, the
    /// input map) and the template catalog.
    pub modules: Vec<Fingerprint>,
    /// Who recorded it.
    pub recorded_by: String,
    /// The task it is evidence for, e.g. `T-0001`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<String>,
}

/// One output from outside the simulation, applied on a tick (M4 4.12d).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct ExternalOutput {
    /// The tick it was applied on.
    pub tick: u64,
    /// Who asked (`llm:<entity>:<node>`).
    pub source: String,
    /// What came back, verbatim (validated again when replayed).
    pub payload: String,
}

/// The actions whose state changed on one tick, and the text typed on it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct InputChange {
    /// The tick.
    pub tick: u64,
    /// New states by action name.
    pub actions: BTreeMap<String, ActionState>,
    /// Text typed on the tick, in order (omitted when none).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub text: Vec<TextInput>,
    /// The tick's device events, in order, for gameplay's input events (M21 21.28; omitted
    /// when none).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub events: Vec<InputEvent>,
}

/// The world's hashes after a tick.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct Checkpoint {
    /// Ticks completed.
    pub tick: u64,
    /// The world hash (what `sim.step` reports).
    pub world: String,
    /// Hashes by part: each component by name, and `@entities`, `@clock`, `@rng`, `@signals`.
    pub parts: BTreeMap<String, String>,
    /// The DDC key of the world's component values here (a cache for field diffs; none when
    /// recorded without stills).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub still: Option<String>,
}

/// The version 0 format (M2 phase 2.8): version 1 without the fields it added, all optional.
pub const VERSION_0: u32 = 0;

/// Reads and checks replay text (version 1, or 0 migrated to 1): every hash, the per-tick
/// hashes and tick order. A version 0 file has no platform, manifest hash, task or per-tick
/// hashes, so runs don't compare them.
pub fn read_replay(text: &str) -> Result<Replay, ReplayError> {
    let mut replay: Replay = concordia_scene::read_document(text)?;
    match replay.version {
        FORMAT_VERSION => {}
        VERSION_0 | VERSION_1 => replay.version = FORMAT_VERSION,
        found => return Err(ReplayError::Version { found }),
    }
    check_hash("header.scene_hash", &replay.header.scene_hash)?;
    check_order("inputs", replay.inputs.iter().map(|i| i.tick), replay.ticks)?;
    // Several agents can be answered on one tick.
    check_ticks(
        "external",
        replay.external.iter().map(|e| e.tick),
        replay.ticks,
        false,
    )?;
    check_order(
        "checkpoints",
        replay.checkpoints.iter().map(|c| c.tick),
        replay.ticks,
    )?;
    check_tick_hashes(&replay)?;
    for (i, checkpoint) in replay.checkpoints.iter().enumerate() {
        check_hash(&format!("checkpoints[{i}].world"), &checkpoint.world)?;
        if let Some(still) = &checkpoint.still {
            check_hash(&format!("checkpoints[{i}].still"), still)?;
        }
        for (part, hash) in &checkpoint.parts {
            check_hash(&format!("checkpoints[{i}].parts.{part}"), hash)?;
        }
    }
    Ok(replay)
}

/// Writes a replay as canonical RON.
pub fn write_replay(replay: &Replay) -> Result<String, ReplayError> {
    Ok(concordia_scene::write_document(replay)?)
}

/// Per-tick hashes (when present) cover ticks 1..=`ticks`: full lines of 64 ticks, then the
/// rest, 16 hex digits each.
fn check_tick_hashes(replay: &Replay) -> Result<(), ReplayError> {
    if replay.hashes.is_empty() {
        return Ok(());
    }
    let ticks = usize::try_from(replay.ticks).unwrap_or(usize::MAX);
    let lines = ticks.div_ceil(TICKS_PER_LINE);
    let fail = |line: usize, reason: String| Err(ReplayError::TickHashes { line, reason });
    if replay.hashes.len() != lines {
        return fail(
            replay.hashes.len().min(lines),
            format!(
                "{} lines for {ticks} ticks; expected {lines}",
                replay.hashes.len()
            ),
        );
    }
    for (i, line) in replay.hashes.iter().enumerate() {
        let in_line = (ticks - i * TICKS_PER_LINE).min(TICKS_PER_LINE);
        if line.len() != in_line * TICK_HASH_HEX {
            return fail(
                i,
                format!(
                    "{} hex digits; expected {}",
                    line.len(),
                    in_line * TICK_HASH_HEX
                ),
            );
        }
        if let Some(bad) = line.chars().find(|c| !c.is_ascii_hexdigit()) {
            return fail(i, format!("{bad:?} is not a hex digit"));
        }
    }
    Ok(())
}

fn check_hash(at: &str, value: &str) -> Result<(), ReplayError> {
    match value.parse::<concordia_terra::WorldHash>() {
        Ok(_) => Ok(()),
        Err(_) => Err(ReplayError::Hash {
            at: at.to_owned(),
            value: value.to_owned(),
        }),
    }
}

/// Ticks must strictly increase and not pass `ticks` (inputs: below it).
fn check_order(
    list: &str,
    ticks_of: impl Iterator<Item = u64>,
    ticks: u64,
) -> Result<(), ReplayError> {
    check_ticks(list, ticks_of, ticks, true)
}

/// Ticks in order within the recording: strictly increasing, or (`strict` false) non-decreasing.
fn check_ticks(
    list: &str,
    ticks_of: impl Iterator<Item = u64>,
    ticks: u64,
    strict: bool,
) -> Result<(), ReplayError> {
    let mut last: Option<u64> = None;
    for (i, tick) in ticks_of.enumerate() {
        let back = last.is_some_and(|l| if strict { tick <= l } else { tick < l });
        if back || tick > ticks {
            return Err(ReplayError::Order {
                at: format!("{list}[{i}]"),
                tick,
                ticks,
            });
        }
        last = Some(tick);
    }
    Ok(())
}
