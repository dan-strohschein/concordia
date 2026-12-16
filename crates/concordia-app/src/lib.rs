//! The composition root: a project's manifest (`concordia.toml`) and the engine modules it runs with.
//!
//! The CLI, the MCP server and the editor all build engines through [`Project`], so the module
//! list lives in one place (ADR-0046).

mod clipboard;
mod error;
mod first_party;
mod manifest;
mod player;
mod project;
mod reports;
mod settings;
mod shared;

pub use clipboard::{Clipboard, OsClipboard};
pub use error::AppError;
pub use first_party::{
    FirstPartyError, FirstPartyPlugin, enable_first_party, first_party, first_party_plugins,
    link_first_party,
};
pub use manifest::{
    AnimSection, AssetsSection, AudioBackendChoice, AudioSection, InputSection, JournalSection,
    Manifest, NavSection, NetRole, NetSection, PhysicsSection, ProjectSection, RenderSection,
    SaveLocation, SavesSection, SceneSection, ScriptModuleKind, ScriptModuleSection,
    ScriptsSection, SimSection, StudioSection, UiSection,
};
pub use player::{ApiCall, Player};
pub use project::{Playback, Project, asset_importers, import_formats, model_importers};
pub use reports::ReportsModule;
pub use settings::AppliedSettingsModule;
pub use shared::{HostedEngine, SharedEngine};
