//! The play-time composition (M19 19.1a, ADR-0400 D1): a project's manifest (`concordia.toml`),
//! the engine modules a game plays with, windowed play as Engine API calls, and the windowed game
//! loop `concordia run` and the player share (M19 19.1b), or play without one. It links no
//! editor or agent crate; `concordia-app` builds on it and adds the tools through
//! [`ProjectTools`]. Without the `render` feature (a server, M22 22.4a) nothing that draws, opens a
//! window or plays sound is linked; the same `concordia.toml` and scenes load.

#[cfg(feature = "render")]
mod clipboard;
mod error;
#[cfg(feature = "render")]
mod game_loop;
#[cfg(feature = "render")]
mod graphics;
#[cfg(not(feature = "render"))]
#[path = "no_graphics.rs"]
mod graphics;
mod manifest;
#[cfg(feature = "render")]
mod player;
mod project;
mod reports;
#[cfg(feature = "render")]
mod settings;
#[cfg(feature = "render")]
mod shaders;
mod tools;
mod windowless;

#[cfg(feature = "render")]
pub use clipboard::{Clipboard, NoClipboard};
pub use concordia_render_types::settings::BackendChoice;
pub use error::{AppError, FirstPartyError, PlayError};
#[cfg(feature = "render")]
pub use game_loop::{ClipboardFactory, GameLoop, LatencyBench, LoopMode, run_game};
pub use manifest::{
    AnimSection, AssetsSection, AudioBackendChoice, AudioSection, InputSection, JournalSection,
    Manifest, NavSection, NetRole, NetSection, PackageSection, PhysicsSection, ProjectSection,
    RenderSection, SaveLocation, SavesSection, SceneSection, ScriptModuleKind, ScriptsSection,
    SimSection, StudioSection, UiSection,
};
#[cfg(feature = "render")]
pub use player::{ApiCall, Player};
pub use project::{Playback, Project, ProjectWith, play_importers};
pub use reports::ReportsModule;
#[cfg(feature = "render")]
pub use settings::AppliedSettingsModule;
#[cfg(feature = "render")]
pub use shaders::{
    ReachedEffect, ReachedMaterial, effective_closure_budget, reached_from, reached_with,
    shader_requests, shader_roots,
};
pub use tools::{PlayTools, ProjectTools, Stage};
pub use windowless::{OnStart, run_windowless};

/// Whether this build links the renderer.
pub const RENDERS: bool = cfg!(feature = "render");
