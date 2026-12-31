//! The player (M19 19.1b, ADR-0400 D1 and D8): plays a game and nothing else. It builds on
//! `concordia-runtime`'s play-time modules and game loop, links no editor or agent crate, never
//! watches files, and writes only to the game's per-user folder (saves, settings, logs and the
//! engine's own state). `concordia-server` plays the same packages with this crate's `Launch`, without
//! the `window` feature. The Engine API is served only by `dev` builds, on localhost.

mod code;
mod error;
mod launch;
#[cfg(feature = "window")]
mod run;

#[cfg(feature = "dev")]
mod dev;

pub use code::{GameCode, MakePlugin};
pub use error::PlayerError;
#[cfg(feature = "window")]
pub use launch::window_for;
pub use launch::{
    GAME_DIR, LOG_FILE, Launch, Package, PlayerProject, PlayerTools, SERVER_CERT, STATE_DIR,
    install_dir,
};
#[cfg(feature = "window")]
pub use run::run;

#[cfg(feature = "dev")]
pub use dev::serve_engine_api;

/// Whether this build serves the Engine API (the `dev` feature, ADR-0400 D8).
pub const ENGINE_API: bool = cfg!(feature = "dev");
