//! The private port gate (M5 5.9, D14): M2 2.9's checks on the reference port, which is reached
//! only through `CONCORDIA_PORT_SRC` and `CONCORDIA_PORT_PROJECT`. The expectations (scene, slice,
//! import folder, oracle runs, playthrough, thread counts, goldens) come from the port project's
//! `port/gate.ron`, so nothing of the game is in this repository. Run by `just gate-port M5`; it
//! fails, never skips, without the port.

pub mod env;
pub mod judge;
pub mod manifest;
pub mod report;
mod session;

use std::ffi::OsString;
use std::path::PathBuf;

pub use env::PortEnv;
pub use manifest::GateManifest;
pub use report::{CheckOutcome, GateReport};
pub use session::snapshot;

/// Why the gate could not run its checks.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PortGateError {
    /// A variable is unset or empty.
    #[error(
        "{} unset: the private gate (`just gate-port M5`) reads the reference port through \
         CONCORDIA_PORT_SRC (its Godot project) and CONCORDIA_PORT_PROJECT (the port project, with \
         port/gate.ron). Set both on the machine that has the port (see private/port-target.md and \
         docs/guides/porting-from-godot.md, \"The private port gate\"); the gate fails, it never skips",
        .vars.join(" and ")
    )]
    Unset {
        /// The unset variables.
        vars: Vec<&'static str>,
    },
    /// A folder lacks a file the gate needs.
    #[error("{var}={}: {file} is missing there", .path.display())]
    Missing {
        /// The variable naming the folder.
        var: &'static str,
        /// The folder.
        path: PathBuf,
        /// The file.
        file: &'static str,
    },
    /// The manifest is unreadable or invalid.
    #[error("{0}")]
    Manifest(String),
    /// The gate could not set up (copying the project, starting the engine).
    #[error("setting up the private gate: {0}")]
    Setup(String),
}

/// Runs the private gate on the port the variables `lookup` gives name.
pub async fn run(lookup: impl Fn(&str) -> Option<OsString>) -> Result<GateReport, PortGateError> {
    let env = PortEnv::from_lookup(lookup)?;
    let text = std::fs::read_to_string(env.manifest())
        .map_err(|e| PortGateError::Manifest(format!("{}: {e}", env.manifest().display())))?;
    let manifest = GateManifest::from_text(&text).map_err(PortGateError::Manifest)?;
    session::Session::start(env, manifest)?.run().await
}
