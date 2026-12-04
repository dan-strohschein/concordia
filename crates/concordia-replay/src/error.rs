//! Replay file errors.

use concordia_scene::SceneError;

/// A replay file could not be read or written.
#[derive(Debug, thiserror::Error)]
pub enum ReplayError {
    /// The text did not parse or match the schema.
    #[error("replay: {0}")]
    Parse(#[from] SceneError),
    /// The file is another format version.
    #[error(
        "replay format version {found} is not supported; this engine reads versions 0 and {}",
        crate::FORMAT_VERSION
    )]
    Version {
        /// The version in the file.
        found: u32,
    },
    /// A hash is not 64 hex digits.
    #[error("replay {at}: {value:?} is not a world hash (64 hex digits)")]
    Hash {
        /// Where, e.g. `checkpoints[2].parts.Transform`.
        at: String,
        /// The value.
        value: String,
    },
    /// Ticks are not in increasing order, or past the recorded length.
    #[error("replay {at}: tick {tick} is out of order (ticks increase and end at {ticks})")]
    Order {
        /// Where, e.g. `inputs[3]`.
        at: String,
        /// The tick.
        tick: u64,
        /// The recorded length.
        ticks: u64,
    },
    /// The per-tick hashes don't cover every tick in full lines of hex digits.
    #[error("replay hashes[{line}]: {reason}")]
    TickHashes {
        /// The line (0-based).
        line: usize,
        /// What is wrong with it.
        reason: String,
    },
    /// A prefix outside the recording.
    #[error("a replay prefix needs 1..={recorded} ticks, got {ticks}")]
    Prefix {
        /// The ticks asked for.
        ticks: u64,
        /// The recorded length.
        recorded: u64,
    },
}
