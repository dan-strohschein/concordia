//! The play-time composition (M19 19.1a, ADR-0400 D1): a project's manifest (`concordia.toml`),
//! the engine modules a game plays with, windowed play as Engine API calls, and the windowed game
//! loop `concordia run` and the player share (M19 19.1b), or play without one. It links no
//! editor or agent crate; `concordia-app` builds on it and adds the tools through
//! [`ProjectTools`].

mod clipboard;
mod error;
mod game_loop;
mod manifest;
mod player;
mod project;
mod reports;
mod settings;
mod shaders;
mod tools;
mod windowless;

pub use clipboard::{Clipboard, NoClipboard};
pub use error::{AppError, FirstPartyError, PlayError};
pub use game_loop::{ClipboardFactory, GameLoop, LatencyBench, LoopMode, OnStart, run_game};
pub use manifest::{
    AnimSection, AssetsSection, AudioBackendChoice, AudioSection, InputSection, JournalSection,
    Manifest, NavSection, NetRole, NetSection, PackageSection, PhysicsSection, ProjectSection,
    RenderSection, SaveLocation, SavesSection, SceneSection, ScriptModuleKind, ScriptsSection,
    SimSection, StudioSection, UiSection,
};
pub use player::{ApiCall, Player};
pub use project::{Playback, Project, ProjectWith, play_importers};
pub use reports::ReportsModule;
pub use settings::AppliedSettingsModule;
pub use shaders::{
    ReachedEffect, ReachedMaterial, effective_closure_budget, reached_from, reached_with,
    shader_requests, shader_roots,
};
pub use tools::{PlayTools, ProjectTools, Stage};
pub use windowless::run_windowless;
