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

/// Reads the runner's output: `SUITE <name> PASS|FAIL assertions=<n> failures=<n>` per suite,
/// `[Suite] label: message` per failed assertion, and Godot's banner line for the version.
pub fn parse_runner_output(text: &str) -> Result<Baseline, TranslateError> {
    let mut godot = None;
    let mut suites: BTreeMap<String, SuiteBaseline> = BTreeMap::new();
    let mut pending: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (n, line) in text.lines().enumerate() {
        let line = line.trim_end();
        if let Some(version) = banner(line) {
            godot = Some(version);
        } else if let Some(rest) = line.strip_prefix("SUITE ") {
            let (name, mut suite) = suite_line(rest).map_err(|e| line_error(n, e))?;
            suite.messages = pending.remove(&name).unwrap_or_default();
            if suites.insert(name.clone(), suite).is_some() {
                return Err(line_error(n, format!("suite {name} is reported twice")));
            }
        } else if let Some(name) = message_suite(line) {
            pending.entry(name).or_default().push(line.to_owned());
        }
    }
    if suites.is_empty() {
        return Err(TranslateError::Oracle(
            "no SUITE lines: is this the runner's output?".into(),
        ));
    }
    Ok(Baseline {
        version: 1,
        godot,
        suites,
    })
}

fn line_error(n: usize, message: impl std::fmt::Display) -> TranslateError {
    TranslateError::Oracle(format!("line {}: {message}", n + 1))
}

/// `Godot Engine v4.7.2.stable.official.ed1daf0bf - https://godotengine.org` → the version.
fn banner(line: &str) -> Option<String> {
    let rest = line.strip_prefix("Godot Engine v")?;
    Some(rest.split_whitespace().next()?.to_owned())
}

/// `[Suite] label: ...` → `Suite`.
fn message_suite(line: &str) -> Option<String> {
    let rest = line.strip_prefix('[')?;
    let (name, after) = rest.split_once(']')?;
    after.contains(':').then(|| name.to_owned())
}

/// `<name> PASS|FAIL assertions=<n> failures=<n>`.
fn suite_line(rest: &str) -> Result<(String, SuiteBaseline), String> {
    let words: Vec<&str> = rest.split_whitespace().collect();
    let [name, verdict, assertions, failures] = words.as_slice() else {
        return Err(format!(
            "expected `SUITE <name> PASS|FAIL assertions=<n> failures=<n>`, got {rest:?}"
        ));
    };
    let passed = match *verdict {
        "PASS" => true,
        "FAIL" => false,
        other => return Err(format!("verdict {other:?} is not PASS or FAIL")),
    };
    let count = |word: &str, key: &str| -> Result<u32, String> {
        word.strip_prefix(key)
            .and_then(|v| v.parse().ok())
            .ok_or_else(|| format!("expected {key}<count>, got {word:?}"))
    };
    Ok((
        (*name).to_owned(),
        SuiteBaseline {
            assertions: count(assertions, "assertions=")?,
            failures: count(failures, "failures=")?,
            passed,
            messages: Vec::new(),
        },
    ))
}
