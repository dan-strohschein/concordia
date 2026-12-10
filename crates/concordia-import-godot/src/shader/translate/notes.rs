//! What translation reports: each construct it approximates, drops or leaves to an agent, at its
//! line, with the engine step that will cover it when one is planned.

use crate::shader::error::At;

/// How a note affects the material.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum NoteKind {
    /// Kept, translated as stated.
    Info,
    /// Translated, but not exactly.
    Approximated,
    /// Not kept (no engine equivalent; harmless to leave out).
    Dropped,
    /// Substituted or left out; an agent should finish it.
    NeedsAgent,
}

/// The step planned to cover a construct (named in hints).
pub mod step {
    /// Per-instance material parameters (`instance uniform`, `INSTANCE_CUSTOM`).
    pub const INSTANCE_PARAMS: &str = "M21 21.10 (per-instance parameters)";
    /// Scene colour and depth reads (`hint_screen_texture`, `hint_depth_texture`, screen space).
    pub const SCENE_READS: &str = "M21 21.15 (SceneColor and SceneDepth)";
    /// Custom lighting (`light()`).
    pub const CUSTOM_LIGHTING: &str = "M21 21.16 (the custom-lighting slab)";
    /// Sky and fog material domains.
    pub const SKY_FOG: &str = "M21 21.17 (sky and fog material domains)";
}

/// One reported construct.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Note {
    /// Where (file index, line, column).
    pub at: At,
    /// How it affects the material.
    pub kind: NoteKind,
    /// The construct (`light`, `SCREEN_UV`, `hint_screen_texture`...).
    pub feature: String,
    /// What happened and what to do.
    pub message: String,
    /// The engine step planned to cover it.
    pub step: Option<&'static str>,
}

impl Note {
    /// A note at `at`.
    pub fn new(
        at: At,
        kind: NoteKind,
        feature: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            at,
            kind,
            feature: feature.into(),
            message: message.into(),
            step: None,
        }
    }

    /// Naming the step that will cover it.
    pub fn planned(mut self, step: &'static str) -> Self {
        self.step = Some(step);
        self
    }
}

/// A construct translation can't express: the shader keeps only its stand-in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unsupported {
    /// Where.
    pub at: At,
    /// The construct.
    pub feature: String,
    /// Why, and what an agent could do.
    pub message: String,
}

impl Unsupported {
    /// An unsupported construct at `at`.
    pub fn new(at: At, feature: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            at,
            feature: feature.into(),
            message: message.into(),
        }
    }
}
