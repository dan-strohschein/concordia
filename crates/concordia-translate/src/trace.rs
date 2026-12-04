//! Behaviour traces → replays and assertions: a Godot trace capture becomes an
//! [`IxBehaviorTrace`], and bindings turn it into a `.replay.ron` (the inputs) and a
//! `.playtest.ron` (assertions over the sampled values), in `concordia-replay`'s formats.

use std::collections::BTreeMap;

use concordia_interchange::IxBehaviorTrace;
use concordia_reflect::Reflect;
use concordia_replay::{Playtest, Replay};
use serde::{Deserialize, Serialize};

use crate::error::TranslateError;

/// Which entities a binding reads (the assertion language's selectors).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum Select {
    /// `tag("..")`: entities with this tag (fields read through `any`).
    Tag(String),
    /// `name("..")`.
    Name(String),
    /// `id("..")`.
    Id(String),
    /// `with(..)`: entities with this component (fields read through `any`).
    With(String),
}

impl Select {
    /// The assertion selector.
    pub fn sel(&self) -> concordia_assert::Sel {
        use concordia_assert::Sel;
        match self {
            Self::Tag(t) => Sel::Tag(t.clone()),
            Self::Name(n) => Sel::Name(n.clone()),
            Self::Id(i) => Sel::Id(i.clone()),
            Self::With(c) => Sel::With(c.clone()),
        }
    }
}

/// How one sampled value reads in the engine.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct PropertyBinding {
    /// The entity (or entities, with `any`).
    pub select: Select,
    /// `Component.field` (vectors get `.x`, `.y`, `.z`).
    pub field: String,
    /// Allowed difference (0: exact).
    #[serde(default)]
    pub tolerance: f64,
    /// A position, converted from Godot space to engine space.
    #[serde(default)]
    pub position: bool,
}

/// How one trace event reads in the engine.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct EventBinding {
    /// The engine signal type.
    pub signal: String,
    /// Ticks early or late it may come.
    #[serde(default)]
    pub window: u64,
}

/// `<name>.bindings.ron`: how a trace's keys read in the imported scene.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct TraceBindings {
    /// The scene the playtest runs on.
    pub scene: String,
    /// Sampled keys.
    #[serde(default)]
    pub properties: BTreeMap<String, PropertyBinding>,
    /// Event names.
    #[serde(default)]
    pub events: BTreeMap<String, EventBinding>,
    /// Keys left out on purpose.
    #[serde(default)]
    pub ignore: Vec<String>,
}

impl TraceBindings {
    /// Reads bindings RON.
    pub fn read(text: &str) -> Result<Self, TranslateError> {
        concordia_scene::read_document(text)
            .map_err(|e| TranslateError::document("trace bindings", e))
    }
}

/// A trace key that became no assertion, and why.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct Unconverted {
    /// The key.
    pub key: String,
    /// Why.
    pub reason: String,
}

/// What one assertion checks, for diffs (`<name>.expected.ron`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct Expectation {
    /// The assertion's canonical text.
    pub assertion: String,
    /// The value it reads (the witness key).
    pub subject: String,
    /// Godot's value.
    pub expected: f64,
    /// The allowed difference.
    pub tolerance: f64,
    /// The frame.
    pub tick: u64,
}

/// A playtest's expectations.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct Expectations {
    /// One per numeric assertion, in order.
    pub assertions: Vec<Expectation>,
}

impl Expectations {
    /// Reads RON.
    pub fn read(text: &str) -> Result<Self, TranslateError> {
        concordia_scene::read_document(text)
            .map_err(|e| TranslateError::document("expectations", e))
    }

    /// Canonical RON.
    pub fn to_ron(&self) -> Result<String, TranslateError> {
        concordia_scene::write_document(self)
            .map_err(|e| TranslateError::document("expectations", e))
    }
}

/// A converted trace.
#[derive(Debug, Clone, PartialEq)]
pub struct Converted {
    /// The inputs.
    pub replay: Replay,
    /// The assertions, over the replay.
    pub playtest: Playtest,
    /// What the numeric assertions expect.
    pub expectations: Expectations,
    /// Keys with no assertion.
    pub unconverted: Vec<Unconverted>,
}

/// Reads a Godot trace capture (`tools/godot-oracle`'s `trace` kind) and its scripted inputs.
pub fn read_godot_trace(
    _json: &str,
    _inputs: Option<&str>,
) -> Result<IxBehaviorTrace, TranslateError> {
    Err(TranslateError::Trace("not yet".into()))
}

/// Converts `trace` with `bindings`; the playtest names `replay_path`.
pub fn convert(
    _trace: &IxBehaviorTrace,
    _bindings: &TraceBindings,
    _replay_path: &str,
) -> Result<Converted, TranslateError> {
    Err(TranslateError::Trace("not yet".into()))
}
