//! The dedicated server (M22 22.4a): hosts a packaged game for the clients that join it. It plays the
//! package as `concordia-player` does ([`concordia_player::Launch`]) but as the network session's
//! server and without a window: no renderer, GPU, window or audio device crate is linked.

mod config;
mod error;
mod run;

pub use concordia_player::GameCode;
pub use config::{CONFIG_FILE, ServerConfig};
pub use error::ServerError;
pub use run::run;
