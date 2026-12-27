//! The composition root: `concordia-runtime`'s play-time modules plus the editor and agent tools
//! (M19 19.1a, ADR-0400 D1).
//!
//! The CLI, the MCP server and the editor all build engines through [`Project`], so the module
//! list lives in one place (ADR-0046). The play-time API is re-exported at its old paths.

mod clipboard;
mod first_party;
mod shared;
mod tools;

pub use clipboard::OsClipboard;
pub use concordia_runtime::{
    AnimSection, ApiCall, AppError, AppliedSettingsModule, AssetsSection, AudioBackendChoice,
    AudioSection, Clipboard, FirstPartyError, InputSection, JournalSection, Manifest, NavSection,
    NetRole, NetSection, NoClipboard, PhysicsSection, Playback, Player, ProjectSection,
    ProjectTools, ProjectWith, RenderSection, ReportsModule, SaveLocation, SavesSection,
    SceneSection, ScriptModuleKind, ScriptsSection, SimSection, Stage, StudioSection, UiSection,
};
pub use first_party::{
    FirstPartyPlugin, enable_first_party, first_party, first_party_plugins, link_first_party,
};
pub use shared::{HostedEngine, SharedEngine};
pub use tools::{AppTools, Project, asset_importers, import_formats, model_importers, packager};
