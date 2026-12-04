//! The Godot runner's baseline: per-suite assertion counts and verdicts.

use std::collections::BTreeMap;

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::error::TranslateError;

/// One suite in the baseline.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub struct SuiteBaseline {
    /// Assertions run.
    pub assertions: u32,
    /// Assertions failed.
    pub failures: u32,
    /// The runner passed it.
    pub passed: bool,
    /// Its failure lines.
    pub messages: Vec<String>,
}

/// `port/oracle/baseline.ron`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct Baseline {
    /// Format version (1).
    pub version: u32,
    /// The Godot that ran it.
    pub godot: Option<String>,
    /// Suites by name.
    pub suites: BTreeMap<String, SuiteBaseline>,
}

impl Baseline {
    /// Canonical RON.
    pub fn to_ron(&self) -> Result<String, TranslateError> {
        concordia_scene::write_document(self).map_err(|e| TranslateError::document("baseline", e))
    }

    /// Reads RON.
    pub fn from_ron(text: &str) -> Result<Self, TranslateError> {
        concordia_scene::read_document(text).map_err(|e| TranslateError::document("baseline", e))
    }
}

/// Reads the runner's output.
pub fn parse_runner_output(_text: &str) -> Result<Baseline, TranslateError> {
    Err(TranslateError::Oracle("not yet".into()))
}
