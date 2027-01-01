//! Concordia core: ids, math, fixed-step time, logging, jobs, deterministic RNG and the DDC store.

pub mod ddc;
pub mod external;
pub mod fs;
pub mod id;
pub mod jobs;
pub mod log;
pub mod machine;
pub mod math;
pub mod patch;
pub mod process;
pub mod quick_hash;
pub mod rng;
pub mod suggest;
pub mod time;
pub mod transient;
pub mod wide;

/// The engine's name (ADR-0008).
pub const NAME: &str = "concordia";

/// The crate version.
///
/// ```
/// assert!(!concordia_core::version().is_empty());
/// ```
pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_matches_cargo_manifest() {
        assert_eq!(version(), env!("CARGO_PKG_VERSION"));
    }

    #[test]
    fn name_is_concordia() {
        assert_eq!(NAME, "concordia");
    }
}
